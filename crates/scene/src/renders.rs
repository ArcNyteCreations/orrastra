// SPDX-License-Identifier: GPL-3.0-or-later
//! How a scene wants to be rendered: how large, how clean, which frames, and into which files.

use std::sync::LazyLock;

use crate::{Kind, Map, Name, Range, Scene, Setting, Value};

/// Where its settings lie in the file.
const RENDER: &str = "render";
const ONLY: &str = "render_only";

/// The settings of renders with the box each is shown in. A scene that says nothing means their defaults, so those never change.
pub fn render_settings() -> &'static [(&'static str, Setting)] {
    &ALL
}

static ALL: LazyLock<Vec<(&'static str, Setting)>> = LazyLock::new(|| {
    let one = |id: &str, name: &str, help: &str, unit: &str, kind, default| Setting {
        id: id.into(),
        name: name.into(),
        help: help.into(),
        unit: unit.into(),
        kind,
        default,
    };
    let number = |[min, max]: [f64; 2], usual, step, decimals| {
        Kind::Number(Range {
            min,
            max,
            usual: Some(usual),
            step,
            decimals,
            whole: decimals == 0,
        })
    };
    let words = |all: &[&str]| Kind::Choice(all.iter().map(|w| Name::from(*w)).collect());
    let share = || number([0.0, 1.0], [0.0, 1.0], 0.01, 4);
    let size = || number([16.0, 16384.0], [16.0, 4096.0], 2.0, 0);
    let switch = |id, name, help, on: bool| one(id, name, help, "", Kind::Switch, on.into());
    vec![
        (
            "Render Size",
            one("width", "Width", "Of the picture, in pixels", "px", size(), 1920.into()),
        ),
        (
            "Render Size",
            one(
                "height",
                "Height",
                "Of the picture, in pixels",
                "px",
                size(),
                1080.into(),
            ),
        ),
        (
            "Render Size",
            one(
                "percent",
                "Scale",
                "Of the width and height: 50 for a quick try",
                "%",
                number([1.0, 1000.0], [10.0, 200.0], 1.0, 0),
                100.into(),
            ),
        ),
        (
            "Render Size",
            one(
                "pixel_aspect",
                "Pixel Aspect",
                "How wide a pixel is seen for its height: 2 for pictures that a cinema stretches to twice their width",
                "",
                number([0.1, 10.0], [0.5, 2.0], 0.01, 3),
                1.0.into(),
            ),
        ),
        (
            "Render Region",
            switch(
                "region",
                "Render Region",
                "Only the part of the picture set below",
                false,
            ),
        ),
        (
            "Render Region",
            switch(
                "region_crop",
                "Crop to Region",
                "The file holds the region alone, and an EXR says where it lies. Off: the rest of the picture is what the file had there before, or black. A \
                 JPEG loses a little of that each time",
                false,
            ),
        ),
        (
            "Render Region",
            one(
                "region_x0",
                "Left",
                "Where the region begins, as a share of the width",
                "",
                share(),
                0.0.into(),
            ),
        ),
        (
            "Render Region",
            one(
                "region_y0",
                "Top",
                "Where the region begins, as a share of the height",
                "",
                share(),
                0.0.into(),
            ),
        ),
        (
            "Render Region",
            one(
                "region_x1",
                "Right",
                "Where the region ends, as a share of the width",
                "",
                share(),
                1.0.into(),
            ),
        ),
        (
            "Render Region",
            one(
                "region_y1",
                "Bottom",
                "Where the region ends, as a share of the height",
                "",
                share(),
                1.0.into(),
            ),
        ),
        (
            "Render Region",
            one(
                "overscan",
                "Overscan",
                "So much more on each side, for shakes and lens effects that are put on later. An EXR says which part is the picture; other \
                 files get larger. A region has none",
                "%",
                number([0.0, 100.0], [0.0, 20.0], 1.0, 1),
                0.0.into(),
            ),
        ),
        (
            "Render Frames",
            one(
                "frame_step",
                "Step",
                "An animation renders every so many frames",
                "",
                number([1.0, 1000.0], [1.0, 10.0], 1.0, 0),
                1.into(),
            ),
        ),
        (
            "Render Frames",
            one(
                "frame_list",
                "Only These",
                "An animation renders only these frames: 1, 5, 10-20 or 1-48x2. Empty: all of the scene",
                "",
                Kind::Text,
                "".into(),
            ),
        ),
        (
            "Render Quality",
            one(
                "spp",
                "Samples",
                "Paths of light for each pixel. Four times as many halve the grain. With a Noise Limit it is the most that a pixel gets, so more of \
                 them cost time only where there is grain",
                "",
                number([1.0, 65536.0], [1.0, 4096.0], 1.0, 0),
                256.into(),
            ),
        ),
        (
            "Render Quality",
            one(
                "noise_limit",
                "Noise Limit",
                "Each part of the picture gets samples until its grain is under this, as the scene's view shows it, where white is 1, and until no lamp \
                 is left that could still light it by more. 0.01 is clean to the eye, 0.05 is a quick try, 0 gives every pixel all Samples",
                "",
                number([0.0, 1.0], [0.0, 0.1], 0.001, 4),
                0.0.into(),
            ),
        ),
        (
            "Render Quality",
            one(
                "min_samples",
                "Min Samples",
                "What every pixel gets before its grain is looked at. 0: as many as the Noise Limit asks for, 64 at 0.01",
                "",
                number([0.0, 65536.0], [0.0, 1024.0], 1.0, 0),
                0.into(),
            ),
        ),
        (
            "Render Quality",
            one(
                "noise_room",
                "Room for Grading",
                "The Noise Limit also holds when the picture is made so many stops brighter or darker later. More takes longer",
                "stops",
                number([0.0, 6.0], [0.0, 3.0], 0.1, 2),
                1.0.into(),
            ),
        ),
        (
            "Render Quality",
            one(
                "max_bounces",
                "Bounces",
                "How many surfaces light comes to at most",
                "",
                number([0.0, 64.0], [1.0, 32.0], 1.0, 0),
                12.into(),
            ),
        ),
        (
            "Render Quality",
            one(
                "clamp_indirect",
                "Clamp Indirect",
                "The most light that one path finds by chance after its first surface. Lower takes out more bright specks, and some of the light \
                 with them. Light that glass and mirrors throw comes out dimmer, most of all in short renders: Caustics on the light and Cast \
                 Caustics on the object bring it back. 0 is no limit. Rendered views go by it too",
                "",
                number([0.0, 1.0e6], [0.0, 20.0], 0.1, 2),
                0.0.into(),
            ),
        ),
        (
            "Render Quality",
            one(
                "filter_glossy",
                "Filter Glossy",
                "Blurs what mirrors and glass throw onto other things, which takes out bright specks there. In themselves they stay as sharp. \
                 The patterns they throw come out softer and dimmer: Caustics on the light and Cast Caustics on the object bring them back. 1 is a \
                 little, 5 the most, 0 is not at all. Rendered views go by it too",
                "",
                number([0.0, 1000.0], [0.0, 5.0], 0.1, 2),
                0.0.into(),
            ),
        ),
        (
            "Render Quality",
            one(
                "time_limit",
                "Time Limit",
                "Each picture stops after so long, however clean it is, but not before each pixel has a sample. 0 is no limit",
                "s",
                number([0.0, 604_800.0], [0.0, 600.0], 1.0, 1),
                0.0.into(),
            ),
        ),
        (
            "Render Quality",
            one(
                "seed",
                "Seed",
                "Another number gives other grain",
                "",
                number([0.0, 2_147_483_647.0], [0.0, 1000.0], 1.0, 0),
                0.into(),
            ),
        ),
        (
            "Render Quality",
            switch(
                "animate_seed",
                "Animate Seed",
                "Each frame has other grain, so it doesn't stick to the screen",
                false,
            ),
        ),
        (
            "Render Quality",
            switch(
                "denoise",
                "Denoise",
                "Takes out the grain that is left, and only where there is some: where the samples made a pixel clean, it stays as it is",
                false,
            ),
        ),
        (
            "Render Quality",
            switch(
                "denoise_steady",
                "Steady Over Frames",
                "Keeps what Denoise leaves from flickering in an animation: each frame also goes by the two before it and the two after, \
                 where they show the same place in the same light. Each frame has other grain then, as with Animate Seed",
                false,
            ),
        ),
        (
            "Render Quality",
            switch(
                "denoising_data",
                "Denoising Data",
                "An EXR without its grain also keeps the picture as it was, and the colors and sides of surfaces, so its grain can be taken \
                 out again in another way without rendering",
                true,
            ),
        ),
        (
            "Motion Blur",
            switch(
                "motion_blur",
                "Motion Blur",
                "What moves while the shutter is open is blurred: objects, lights with their shadows, and everything when the camera moves. \
                 Nothing smears over a cut or a jump",
                false,
            ),
        ),
        (
            "Motion Blur",
            one(
                "shutter",
                "Shutter",
                "How long the shutter is open, in frames. 0.5 is the 180 degrees of film, 1 is 360. A camera can have its own in Camera Body",
                "",
                number([0.001, 2.0], [0.05, 1.0], 0.05, 3),
                0.5.into(),
            ),
        ),
        (
            "Motion Blur",
            one(
                "shutter_at",
                "Shutter Position",
                "Where the open time lies: it starts at the frame, has it in its middle, or ends at it",
                "",
                words(&["start", "centre", "end"]),
                "centre".into(),
            ),
        ),
        (
            "Motion Blur",
            one(
                "shutter_curve",
                "Shutter Curve",
                "How open the shutter is over its time, as pairs of time and how open it is. 0:0 0.2:1 0.8:1 1:0 opens and closes softly, 0:0 0.5:1 1:0 \
                 more so, and 0:1 1:0 leaves a trail on one side. Empty: open alike all the time",
                "",
                Kind::Text,
                "".into(),
            ),
        ),
        (
            "Motion Blur",
            one(
                "shape_steps",
                "Shape Steps",
                "So many times a shape is worked out while the shutter is open, when it bends, is cut or changes in any other way. More for what does it \
                 quickly. What only moves and turns as a whole needs none",
                "",
                number([1.0, 128.0], [4.0, 64.0], 1.0, 0),
                16.into(),
            ),
        ),
        (
            "Motion Blur",
            one(
                "rolling",
                "Rolling Shutter",
                "Reads the picture line by line, as phones and many video cameras do: what is fast leans",
                "",
                words(&["off", "top_bottom", "bottom_top", "left_right", "right_left"]),
                "off".into(),
            ),
        ),
        (
            "Motion Blur",
            one(
                "rolling_share",
                "Line Time",
                "How long each line is open, of all the time the shutter takes",
                "",
                number([0.001, 1.0], [0.01, 1.0], 0.01, 3),
                0.1.into(),
            ),
        ),
        (
            "Curves",
            one(
                "curve_shape",
                "Curve Shape",
                "How curves with a radius are drawn: bent tubes that are round all the way, tubes that go straight from point to point, or flat \
                 ribbons that are lit as if they were round, the quickest for much fur that is far away",
                "",
                words(&["ribbons", "thick", "thick_linear"]),
                "thick".into(),
            ),
        ),
        (
            "Render File",
            one(
                "output",
                "Render File",
                "Beside the scene's file unless it says a drive. #### is the frame with so many digits; also {scene}, {camera}, {date} and \
                 {version}, the next number that is free. It ends in .exr, .png, .tif or .jpg",
                "",
                Kind::Text,
                "renders/{scene}_####.exr".into(),
            ),
        ),
        (
            "Render File",
            one(
                "exr_codec",
                "EXR Compression",
                "All but B44 and Pxr24 keep every number. PIZ is the smallest for grainy pictures",
                "",
                words(&["zip", "zips", "piz", "rle", "none", "pxr24", "b44", "b44a"]),
                "zip".into(),
            ),
        ),
        (
            "Render File",
            switch(
                "exr_half",
                "Half",
                "Colors in an EXR have 16 bits in place of 32: half the size, and fine for grading. Depth and numbers of objects keep 32",
                false,
            ),
        ),
        (
            "Render File",
            one(
                "bits",
                "Bits",
                "For each color, in PNG and TIFF",
                "",
                words(&["8", "16"]),
                "8".into(),
            ),
        ),
        (
            "Render File",
            one(
                "quality",
                "JPEG Quality",
                "JPEG always loses a little",
                "",
                number([1.0, 100.0], [50.0, 100.0], 1.0, 0),
                90.into(),
            ),
        ),
        (
            "Render File",
            switch(
                "layers",
                "Layers",
                "An EXR also has the depth, the place and the way surfaces face, and the numbers of objects and materials, under Blender's names",
                false,
            ),
        ),
        (
            "Render File",
            switch(
                "light_passes",
                "Light Passes",
                "An EXR also has the light in parts that add up to the picture, under Blender's names: scattered, shining and let through, each \
                 straight from lights and over other surfaces, with the colors of the surfaces, and what glows and what is behind everything. They \
                 keep their grain, so with Denoise they add up to the noisy picture. Takes longer, and 200 MB of the graphics card's memory for each million pixels",
                false,
            ),
        ),
        (
            "Render File",
            switch(
                "mattes",
                "Cryptomatte",
                "An EXR also has a mask of every object and every material, soft at the edges and where things are blurred, for a compositor to pick \
                 them by a click. Those of the same name share one",
                false,
            ),
        ),
        (
            "Render File",
            switch(
                "preview",
                "PNG Beside EXR",
                "Also writes the picture as it looks on the screen",
                true,
            ),
        ),
        (
            "Render File",
            switch(
                "overwrite",
                "Overwrite",
                "Off: an animation renders only the frames that are missing or broken",
                true,
            ),
        ),
        (
            "Render File",
            switch(
                "placeholders",
                "Placeholders",
                "An empty file takes the place of a frame while it renders, so several PCs can share an animation. Delete the \
                 empty files of a PC that crashed, or its frames stay out",
                false,
            ),
        ),
        (
            "Render File",
            switch(
                "metadata",
                "Say How It Was Made",
                "The files name the scene, frame, camera, size, samples and time. Never a person or a folder",
                true,
            ),
        ),
        (
            "Render File",
            one("note", "Note", "Goes into the files too", "", Kind::Text, "".into()),
        ),
        (
            "Render Words",
            switch(
                "burn_in",
                "Burn In",
                "Writes the words below into the picture itself, at the bottom. An EXR stays clean: its PNG and a video made of it get them. \
                 A region without Crop to Region gets none",
                false,
            ),
        ),
        (
            "Render Words",
            one(
                "burn_what",
                "Words",
                "Which, in this order: scene, date, time, frame, camera, lens, focus, size, samples, seconds, note",
                "",
                Kind::Text,
                "scene frame camera lens".into(),
            ),
        ),
        (
            "Render Words",
            one(
                "burn_size",
                "Letter Size",
                "Of the picture's height",
                "%",
                number([0.5, 20.0], [1.0, 6.0], 0.1, 1),
                2.4.into(),
            ),
        ),
        (
            "Render Words",
            switch(
                "burn_back",
                "Dark Behind",
                "The words stand on a dark box, so they can be read on anything",
                true,
            ),
        ),
        (
            "Render Video",
            switch(
                "video",
                "Make a Video",
                "The pictures of an animation become a video too, once all are there. They stay, and Render > Make Video makes another one of them at any time",
                false,
            ),
        ),
        (
            "Render Video",
            one(
                "video_file",
                "Video File",
                "Empty: beside the pictures, with their name. Takes the same words in braces as Render File",
                "",
                Kind::Text,
                "".into(),
            ),
        ),
        (
            "Render Video",
            one(
                "video_codec",
                "Video Codec",
                "h264 is small and plays everywhere (.mp4). prores and dnxhr are for editing programs (.mov). prores_4444 also keeps what is see-through. \
                 ffv1 loses nothing (.mkv)",
                "",
                words(&["h264", "prores", "prores_4444", "dnxhr", "ffv1"]),
                "h264".into(),
            ),
        ),
        (
            "Render Video",
            one(
                "video_quality",
                "Video Quality",
                "Of h264: 100 is a large file that hardly loses anything. The others have the quality they are made for",
                "",
                number([0.0, 100.0], [40.0, 100.0], 1.0, 0),
                80.into(),
            ),
        ),
        (
            "Render Video",
            one(
                "video_keys",
                "Keyframe Interval",
                "Of h264: so many frames from one whole picture to the next. 1 is the quickest to scrub through, more makes a smaller file",
                "",
                number([1.0, 1000.0], [1.0, 48.0], 1.0, 0),
                12.into(),
            ),
        ),
        (
            "Render Video",
            one(
                "video_sound",
                "Sound",
                "A sound file that goes into the video. It begins with the first frame of the scene",
                "",
                Kind::Text,
                "".into(),
            ),
        ),
    ]
});

impl Scene {
    fn render(&self) -> Option<&Map> {
        self.top(RENDER)?.map()
    }

    /// The only objects that its renders show. Said in the copy of a scene that is rendered, never in a person's own.
    pub fn renders_only(&self) -> Option<&[Value]> {
        self.top(ONLY).and_then(Value::list)
    }

    pub fn render_only<'a>(&mut self, objects: impl IntoIterator<Item = &'a Name>) {
        let all = objects.into_iter().map(|o| Value::Text(o.clone())).collect::<Vec<_>>();
        self.set_top(ONLY, Value::List(all.into()));
    }

    /// The value of one of [`render_settings`]: the default where the file says nothing we know.
    pub fn render_setting(&self, id: &str) -> &Value {
        let (_, setting) = ALL.iter().find(|(_, s)| *s.id == *id).expect("it is one of ours");
        // the old app had the later ones in a list of their own inside the first
        let said = self
            .render()
            .and_then(|all| all.get(id).or_else(|| all.map("options")?.get(id)));
        said.filter(|v| setting.refuses(v).is_none())
            .unwrap_or(&setting.default)
    }

    pub fn set_render(&mut self, id: &str, value: Value) {
        let mut all = self.render().cloned().unwrap_or_default();
        all.set(id, value);
        self.set_top(RENDER, Value::Map(all));
    }
}
