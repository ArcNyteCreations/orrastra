# What the old app answers

The old app ([orrun-fx](https://github.com/ArcNyteCreations/orrun-fx), read only) as it stood at `c597f03`, December 30, 2026,
written down so the new one can be checked against it. Nothing here is private: the scenes are the old repo's own test
scenes, made by a script.

| File | What |
| --- | --- |
| `scenes/67.zip` | 20 scenes saved by the old app's format 67, copied unchanged. **Never made again**: every later build must open them |
| `scenes/cameras.orrun` | Cameras in every way the old app has them, with cuts, made by `cameras.py`. Never made again either |
| `scenes/69.zip` | 6 scenes made by `objects.py` and saved by format 69: `places` and `constraints` (an object for every way to place one), `bricks`, `references` (uses `prop` twice), `asset`. Never made again either |
| `answers/objects/NAME.jsonl` | Where the old app has every object of a scene at frames 0, 1 and 24 |
| `answers/scenes/NAME.scene.json` | What the old app holds after opening that scene (brought up to its format 69) |
| `answers/scenes/NAME.nodes.jsonl` | The result of every node in it at frame 0, one line a node |
| `answers/scenes/NAME.seconds.json` | How long opening it and each node took |
| `answers/node-types.jsonl` | All 524 node types: inputs, outputs, and settings with their limits and defaults |
| `answers/node-results.jsonl` | Each node type's result with default settings, with nothing wired in where it allows that |
| `answers/node-seconds.jsonl` | How long each of those took |
| `answers/nodes/FAMILY.jsonl` | The 198 node types of stage 2, and the materials of stage 3, with other settings, real and wrong things wired in, and at frames 0, 1 and 24: one case a line |
| `answers/nodes/sources.json`, `sources.jsonl` | The small nodes that are wired into those cases, and all that each of them gives at frame 0 |
| `answers/nodes/sources-moving.jsonl` | The sources that change with time, at frames 1 and 24 |
| `answers/nodes/no-difference.jsonl` | Settings that never changed an answer there, however they were tried: those cases don't prove that the setting works |
| `answers/tables/*.jsonl` | Expressions, Point Code, key curves and random numbers, one case a line |
| `answers/cameras.jsonl` | The ten `camera_*` node types with other settings and wires, the paths of shakes and rigs, which pixel a point lands on for each lens, and what the camera commands made, one case a line |
| `cameras.py` | Wrote it, run by the old app's own Python |
| `answers/curves.jsonl` | What the old app's `curve_edit` and `curve_split` leave of round and sharp curves, open, closed and NURBS, one case a line |
| `curves.py` | Wrote it, run by the old app's own Python |
| `answers/paint.jsonl` | The masks, rules, textures and layers of paint with other settings, at 24 places of a surface, one case a line |
| `paint.py` | Wrote it, run by the old app's own Python |
| `answers/commands.jsonl` | All 749 commands with their inputs |
| `coming.tsv` | Every old node type and command: which stage of the plan brings it, or `dropped`, and its group. Change a line when the plan changes; a test fails when one is missing |
| `answers/pictures/NAME.png` | The final render of a scene at frame 0: 320 x 180, 256 samples a pixel, seed 0, not denoised |
| `pictures.tsv` | How far a picture of ours may be from each of those and still count as the same (below) |
| `answers/pictures.jsonl` | Which node was shown, for a scene saved with none shown |
| `files` | A picture, a sound, a lamp and three texts for the nodes that read files, made by `cases.py` |
| `speed.py` | Times the old app's Point Code over 10 million points; `crates/nodes/tests/speed.rs` does the same with ours |
| `export.py` | Wrote all of `answers`; run by the old app's own Python. The node types were done in four parts to save memory, then put together in order |

## Reading a result

- An array has its `shape` and `type`, `min`, `max` and `mean` per column, and `rows`: up to 12 evenly spread rows, whose
  places are in `at`. Numbers keep 7 digits.
- A field has `bounds` and `distance` at a 4 x 4 x 4 lattice, x slowest, that reaches 20% outside the bounds (`FieldModel` in
  `export.py`). A terrain has heights on a 6 x 6 grid. A formula has its value at the 8 places in `PLACES`.
- `wired` says which node, with its own defaults, fed each kind of input. `refused` is the old app's error text: a node that
  needs a file or a special input says so, and that is its answer. `not_tried` says why. Text over 200 characters is cut.
- `{"is": "Settlement"}` and the like: a thing of the old code with no plain meaning. Only its kind is noted. **40 of the 470
  results in `node-results.jsonl` hold no more than that** (all of `camera_*`, most of `skin_*` and `plant*`), so they say that
  the node works, not that its result is right. Don't count them as checked.

## A case in `answers/nodes`

- `nodes` has the node under test, `it`, and in a loop the few it needs around it: `type`, `params` (only what differs from the defaults), `keys`
  (`[frame, value, kind]` for each keyed setting) and `muted`. `wires` are `[node.output, node.input]`. A node named there but not in
  `nodes` is one of `sources.json`, with the wires that lead to it. `frame` is 0 when it is not given, at 24 frames a second.
- `result` has every output of `it`, or only the one that `read` names. `refused` is the error text and `when` says where it came up: `set` (the setting
  or wire is not accepted), `worked out`, or `broke` (a slip in the old code, nothing to copy). `FILES` stands for the folder `files`.
- A value is worked out on the 12 points of the source that `on` names, one row a point; `everywhere` is one answer for all of them.
- A geometry's `same_as` names what is exactly as in a source wired straight in, so only the rest is written out. An attribute of up to 12 rows
  has them all; a longer one is an array as above. `made_real` is a geometry of copies after making them real.
- A field also has `rays` (start, way, how far to the surface, none for a miss) and `tags` (what its parts are made of).

## The tables

- `expressions`: `at` is the answer at frames 0, 1, 10.5 and -7, at 24 frames a second, where `value` is 2.5, `I` is 3, `ch("box.size.x")` is 0.75 and
  `ch("ball.radius")` is 1.25. `refused` in place of `at`: it can't be read at all.
- `point-code`: run by the Point Code node on `sheet` of `sources.json` at frame 10, with a, b, c, d = 1.5, 0.25, -2, 10. The result names what the code changed.
- `keys`: a channel as a scene file holds it, and its value at the frames in the first line.
- `random`: what NumPy 2 draws from a seed, which the old nodes scatter and shuffle with; also Python's own and the ones in expressions.

These come from `tables.py`. Numbers keep 13 digits, in `point-code` 7.

`coming.tsv` follows `KEEP-OR-DROP-GAPS.md` and section 7 of the plan. Where those name no stage (import, the library, reference pictures), it is a guess, and
each stage settles its own when it starts.

## Where an object stands

`answers/objects/NAME.jsonl` starts with a line on what the scene shows: `display` (the one displayed node), `shown` (the other objects
switched on, also in renders) and `outputs` (Effect Output nodes, always drawn). Then one line for each object and frame:

- Matrices are the upper three rows of a 4 x 4 one, row by row, for columns of `x y z 1`, rounded to 9 places. `own` is the object's place before
  anything carries it, `hung` what its parent puts in front, `carried` that with its constraints, and `place = carried * own`.
- `says` is what the old app's sidebar showed. It stands before the parent: a child's `says` is not its place in the world.
- `box` and `points` (number of the point, place) or `rays` (start, way, how far to the surface, none for a miss) are of the finished shape, in the world.
- In `places`, `c14` takes only the turn of a parent that is purely mirrored. Which axis the old app picks there hangs on rounding: don't compare it.
- `record` false: the scene has no object record for it, but it is drawn. `props`: its settings as saved. In `places` the names of
  the objects say what each one is; the `stored_only` boxes have deltas, locks and rotation modes, which the old app kept but never used.

## Paint

The first line of `answers/paint.jsonl` has the places, which way the surface faces there, what the old app measures of it, and `under`: the look below the paint. Its
normal is the way the surface faces, its tangent the first of the old app's frame, square to that and to z (to x where it faces z).

- A case has `nodes`, `wires` and what is `read`. A mask is one number a place. A texture has what it gives to each of four channels. Layers have only the channels
  they changed.
- **Not the same on purpose:** how bright a color is goes by Rec.709, as our colors do, not by ACEScg (`paint.py` was run so). A fill that sets Specular
  doesn't set Metallic too, which was there for records older than nodes. Light below 0 is 0 in both, though the old reference let it through.
- **More than there:** a folder that is blended as one layer, all of Blender's blend modes, an opacity for each channel.
- **Not in it:** `tex_image` (its test has numbers worked out by hand), Blur, Sharpen and Warp of a layer, which look at what lies beside a place, and the types that take whole records or
  names of faces.

## Cameras: where ours is another

- **Names.** `target` of `aim_camera` is `aim`, `subject` of the others `object`: names of our commands have one meaning each. `list_cameras` says
  what a changing command answered itself. An old scene's camera becomes an object, and its nodes keep their names and numbers.
- **create_camera** measures shapes exactly, where the old app was up to 1% too large, so the camera stands that much nearer. Only plain shapes
  count, evenly spread in scenes of over 5,000 objects. The old one stops at a shape that is animated.
- **A camera on a parent** is carried like all else: aim, focus and what it follows are right in the world. The old app mixed the two spaces. The
  parent's scale moves the camera and changes nothing about its lens. What is followed counts by its origin.
- **Looking straight up or down** keeps the side the camera had, where the old one could turn over.
- **Between two frames** a path goes evenly from one to the next. A setting that only one of two joined takes names is mixed with its usual value.
- **A fisheye by numbers** is black beyond its widest angle, where the old formula folds back.
- **View settings** are only those that draw something: no focus peaking, picture pair, picture behind, lamps, motion paths, size of the camera's lines, and no
  offset of the frame.
- **Not here yet:** a shake from crashes, footsteps and explosions, and following a joint (stage 5); an own projection as code, which draws as a
  plain camera; a map of distortion. Kept with the scene and not drawn yet: focus, blades, tilt, colored edges, cat's eye, the picture in the
  bokeh, shutter (piece 16), the pair of pictures for two eyes (piece 23).

## What the old app needs

Its own compiled core (`orrunfx-core`, built from `native` in its repo; `cases.py` stops without it), NumPy, SciPy, fontTools, manifold3d, the slangpy wheel
that its repo patches, and on Linux `apt-get install libegl1` for the nodes that read pictures.

## When a picture is the same

`orrastra-judge old FOLDER` holds our pictures to the nine finals, by the limits in `pictures.tsv`: the mean of FLIP, its 99th of 100, and its worst
tile of 16 x 16 pixels. Not pixel for pixel, because the engine is another one.

- **Ours is rendered as the old one was:** 320 x 180, frame 0, no noise removal, the scene's own exposure and view, which is AgX in all nine, in the
  form of the old app's `orrunrender/display.py`. With far more samples than its 256, so that the only grain is the old one's.
- **A limit is the old picture's own grain, and a little room.** The grain is how far two renders of the old app are apart that differ only in their
  random numbers (`export.py grain`), which is more than one of them is from a clean one. The room is 0.02 for the mean, 0.08 for the 99th of 100 and 0.04
  for the worst tile. A picture that is a twentieth darker, or moved by one pixel, is already over it, but not in
  `cottage_interior`: it has so much grain that a tenth darker goes through. That one wants a far longer render of the old app.
- **What is meant to be better is written in the notes,** and only then is a limit raised, for that picture, in the same change.
- `stage` is when the last kind of node comes that the scene needs. Until then the picture waits, and `orrastra-judge` says so.

## What these are good for

- `cases.py OUT TYPES.txt` makes `answers/nodes` again in about three minutes; two runs with different hash seeds gave the same files.
- Every node result was worked out twice with a different hash seed, and gave the same answer. One render was made twice too, the same to the pixel.
- They came from Linux on a 4-core cloud machine without a graphics card, renders on Mesa's lavapipe. So the times are
  the processor's, for finding a slow spot, not for a race on another PC, and render times were not kept.
- The pictures still have grain, more in dark scenes. Compare shape, light and color, not single pixels.

## Not here yet

- The node results of `night_lake` and `mountain_morning`, whose landscapes were not done after ten minutes on the cloud
  machine, and renders of those two, `cave` (over 15 minutes) and `old_ruin`. `dam_break` and the like move and are
  not rendered; `cloth_gate` and `clothes` have no nodes.

- Anything from the owner's PC with its RTX 4090: honest render times, preparation times, long clean renders, and times
  for a big real scene. Those answers stay private where the scene is.
- Characters. The old repo has 7 scenes of them in `67-people.zip`; what the old app reads from them is in the project's shared
  files, `orrastra/old-app-answers-people/`, with what was found about the licences. They come with stage 5.
- Things that move. How close is close enough gets written down before each solver is built (stage 5).
- Finished shapes of the owner's towns and landscapes, which must look exactly the same.
