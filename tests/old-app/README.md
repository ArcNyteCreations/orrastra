# What the old app answers

The old app ([orrun-fx](https://github.com/ArcNyteCreations/orrun-fx), read only) as it stood at `c597f03`, December 30, 2026,
written down so the new one can be checked against it. Nothing here is private: the scenes are the old repo's own test
scenes, made by a script.

| File | What |
| --- | --- |
| `scenes/67.zip` | 20 scenes saved by the old app's format 67, copied unchanged. **Never made again**: every later build must open them |
| `scenes/69.zip` | 6 scenes made by `objects.py` and saved by format 69: `places` and `constraints` (an object for every way to place one), `bricks`, `references` (uses `prop` twice), `asset`. Never made again either |
| `answers/objects/NAME.jsonl` | Where the old app has every object of a scene at frames 0, 1 and 24 |
| `answers/scenes/NAME.scene.json` | What the old app holds after opening that scene (brought up to its format 69) |
| `answers/scenes/NAME.nodes.jsonl` | The result of every node in it at frame 0, one line a node |
| `answers/scenes/NAME.seconds.json` | How long opening it and each node took |
| `answers/node-types.jsonl` | All 524 node types: inputs, outputs, and settings with their limits and defaults |
| `answers/node-results.jsonl` | Each node type's result with default settings, with nothing wired in where it allows that |
| `answers/node-seconds.jsonl` | How long each of those took |
| `answers/pictures/NAME.png` | The final render of a scene at frame 0: 320 x 180, 256 samples a pixel, seed 0, not denoised |
| `answers/pictures.jsonl` | Which node was shown, for a scene saved with none shown |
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

## Where an object stands

`answers/objects/NAME.jsonl` starts with a line on what the scene shows: `display` (the one displayed node), `shown` (the other objects
switched on, also in renders) and `outputs` (Effect Output nodes, always drawn). Then one line for each object and frame:

- Matrices are the upper three rows of a 4 x 4 one, row by row, for columns of `x y z 1`, rounded to 9 places. `own` is the object's place before
  anything carries it, `hung` what its parent puts in front, `carried` that with its constraints, and `place = carried * own`.
- `says` is what the old app's sidebar showed. It stands before the parent: a child's `says` is not its place in the world.
- `box` and `points` (number of the point, place) or `rays` (start, way, how far to the surface, none for a miss) are of the finished shape, in the world.
- `record` false: the scene has no object record for it, but it is drawn. `props`: its settings as saved. In `places` the names of
  the objects say what each one is; the `stored_only` boxes have deltas, locks and rotation modes, which the old app kept but never used.

## What these are good for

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
