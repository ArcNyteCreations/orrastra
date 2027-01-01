# How Orrastra is put together

The core design, as it is built. The plan's section 3 says what it is for; this says how. What is settled in code is in [DECISIONS.md](DECISIONS.md).

## The parts

| Crate | What | Knows nothing of |
| --- | --- | --- |
| `slang` | Build scripts turn Slang files into programs for the card | everything else |
| `gpu` | The card: memory, programs, turns of work | scenes, toolkits |
| `scene` | A scene, its versions, old files in and out, what each node type is | the card, windows, threads |
| `color` | From light to the colors of a screen: views, exposure, tables | the card, scenes, windows |
| `jobs` | The workers: long work beside the window, by urgency and by the memory there is, a big job shared out | everything but `store` |
| `store` | Data in blocks that never change, in memory or on disk; the one budget for memory, and the limit for the card's | what the data is |
| `geometry` | Points, faces and curves as columns of blocks, and formulas over them | nodes, scenes |
| `levels` | Geometry in levels of detail, for whoever looks at it from somewhere | nodes, scenes, the card |
| `field` | Shapes as recipes of solids and cuts, worked out in Rust and on the card | nodes, scenes |
| `exchange` | Model files of other programs: what is in one, and its points and faces piece by piece | scenes, nodes |
| `nodes` | What each type of node does, and the engine that works out what is wanted | the card, windows |
| `core` | The one list of commands, undo, Python, what the panels read | the card, toolkits |
| `tools` | The frame around every tool: numbers that follow the hand, typing, locks, the strip, the ring | the card, windows |
| `strokes` | Brushes and strokes: from what a hand does to where each dab lies | shapes, the card, windows |
| `paint` | What strokes leave on a surface, in tiles | shapes (only where a surface is), the card, windows |
| `sculpt` | What a brush does to a shape, and what it leaves there | nodes, the card, windows |
| `view` | The 3D view: draws shapes into an image | toolkits |
| `render` | The picture engine: follows paths of light through shapes, on a thread of its own | nodes, scenes, toolkits |
| `denoise` | Takes the grain out of a picture on the card | who made the picture, scenes, toolkits |
| `output` | The processes that render: a scene in, picture files out | windows |
| `ui` | Our own toolkit | scenes |
| `window` | What is inside our window, made with `ui`: takes input, gives pictures, opens nothing itself | winit |
| `app` | The program: opens `window` with winit, brings the clipboard, file dialogs and screen readers | |

**What the window gets**, and all it gets:

- From `core`: the list of commands with everything a menu, search or key needs; `ask(command, inputs)`; the newest `State`; what panels read;
  the running jobs; the tool layer, which takes plain input (the ray under the pointer, keys, pressure) and gives commands and lines to draw.
- From `view`: `draw(work, image, camera, state)`. The image is the hand-over: the window draws it like any other.
- From `gpu`: the `Card`, and `Screen` and `Painter`, which own the window's pictures and the thread that draws them.

## Threads

| Thread | Does | Never |
| --- | --- | --- |
| Window | Takes input, lays out what is visible, hands over a list of things to draw | Files, waiting, work that grows with the scene, freeing a scene |
| Draw | Owns the screen; draws the newest list. The only one that waits for the card and the screen | Making programs once the window is open |
| Renders | Feeds the card with paths, hands out the newest picture of them | Waiting for the window, touching the screen |
| Scene | Decides the order of changes and publishes the new version | Files, long work |
| Workers, one a core | Jobs: opening, saving, long commands, scripts' changes, working out nodes, what panels read, making programs, freeing old versions | Changing the published scene |
| Journal | Writes down what changed, and forces it to the disk | Holding up the scene |
| Simulations | Decides what is simulated, starts the process that does it, moves frames with the scene | Simulating |
| Python | Processes of their own (below) | |

**One way in, one way out.** Whoever wants a change sends a command to the scene thread. Whoever wants to know reads the newest
`State`, a pointer swapped whole. No lock is held longer than it takes to copy a pointer, so nobody can hold up the window.

**A limit, kept by a test.** Every command runs on a made-up scene of 50,000 nodes, and the test fails above 1 ms, unless the command says it
is long; those are held to 50 ms. That counts for a few picked nodes; with more it grows with what is changed, not with the scene (moving 5,000 at once takes about 10 ms). Stop Script waits in the same line. A long one (select all, deleting thousands) keeps its place in line, because what comes after it may count on it; the window goes on meanwhile. A script is
worked out on a worker from the version it saw and put in with one swap. If the
scene changed meanwhile, its commands are done again on the newer one, with the names its own new nodes got there; when it had read something that is different now,
nothing is put in and the person is told. Commands that wait in line give way to a newer one of the same drag. A command is never cut off
halfway; the slowest one is kept for the speed display.

**Old versions are freed by a worker.** Dropping the last pointer to a version frees all that only it held. So versions that fall out of undo, and
those the window has read, are sent to a worker to be dropped.

## The scene

- A `Scene` never changes. An edit makes a new one that shares everything untouched, so a version costs what the edit touched. Nodes
  and wires sit in shared sorted maps; a node is `Arc`ed and has its type, settings, place in the file, and *whatever else the file said
  about it*.
- **Nothing in a file is lost:** what we don't know, at any level, stays beside what we know, through edits, moves and copies, and is written back.
  Older formats are converted step by step as plain data, before anything is typed, so a step carries unknown parts along.
- **Numbers** are written as Python writes them. Only one that would come out differently keeps its text.
- **Our own format, `.orrastra`, counts from 1.** Each change of format brings a step that converts the one before (`scene/steps/`). Formats 67 to 69 of the old app are opened, turned into that app's newest and then into ours; the test compares
  every node with that app's own conversion (`tests/old-app/answers/scenes`) and every object's place with where it had it (`answers/objects`). An old file is never written to: saving makes a new one beside it.
- **A file from a newer Orrastra** opens with what we know, says so in a bar, and is never saved over: Save asks for another name.
- `State` = the scene, what is picked, and which version is on disk. **Undo** is a list of states with names, so it brings back what was picked too. The
  frame, the camera and the open panels belong to the sitting, not to the state: playing makes no versions, and undo leaves them alone.
  Undo ends where a scene was opened. It keeps 1,000 steps, or as many as fit in 1 GB (a quarter of the memory for results where that is less), and says when it forgets.
- A drag is one step: its commands carry the same gesture number, and each replaces the last. What changes nothing is no step and keeps redo, and so does a drag that was given up.
- A step keeps its command and inputs, so *Adjust Last Operation* can run it over with other numbers, and *Repeat Last* do it again. *Repeat Step*, or the arrow beside a step in the list, does an older one again, about the middle of what is picked now. *What the Last Step Used* picks what was picked when a step was done. It knows whether a person or a script made it.
- Settings that hold big text in old files (strokes, parts) stay as shared text; nothing copies them. On disk they lie in packs, see below.

## Scene files

All of it is in `crates/scene` and runs in jobs. The commands are in `core/commands/files.rs`, what opens over the window in `window/files.rs`.

- **`shot.orrastra` is JSON; big data lies in packs beside it,** in `shot.orrastra.data`. A text of more than 64 KB goes there and the file names it by its sum (`scene/data.rs`). A save writes
  only what is not there yet. A piece that is missing stays named, so putting the folder back is all it takes. *Clean Up* takes out what neither the scene nor a kept file names; nothing does so by itself.
  A save and *Clean Up* hold a lock in that folder, because another Orrastra can have the same scene.
- **Saving is whole or not at all** (`scene/files.rs`): packs first, then the file beside the old one, forced to the disk, swapped in. A test stops it at each step. The ones before are kept, `shot.orrastra1` the newest (a preference says how many), and an original of an older format for good, as
  `shot.format1.orrastra`. A file that another program holds is tried again for a while. Saves are done one after the other, and the scene has its new name only once the file is there.
- **Files a scene uses** (`scene/outside.rs`). A setting holds the full path while the scene is open. The file has a table, `files`, with the way from the scene, size, date and sum of each. On opening, the way from the scene is tried first, then the
  full path, so a folder that moved, or a drive with another letter, changes nothing. What is a path is known by its look, so the files of nodes that aren't here yet are listed too. `####` stands for a row of numbered files.
  **A server is not looked at by itself:** that signs in there, and a scene from someone else can name any. It waits until the person looks there, opens or saves there, or puts it in the preference *Trusted Servers*.
  **A name that comes by a wire** opens only files in the scene's folder, or ones that the scene also names in full in some text (`Scene::may_open`, asked by `Call::file_named`). Otherwise a script of an AI, or a scene from someone else, could
  put the name of any file together from pieces that nobody sees as a path.
  A missing file keeps its path. It is looked for by name, then by sum; finding one by hand offers the others that lie the same way from there.
- **One file to send** (`scene/one_file.rs`): a zip of a folder with the scene, its packs and its files. Opening it makes that folder beside it. *Collect Files* copies outside files into `files` beside the scene.
  **No file leaves the computer unseen:** whoever made the scene can have named any. Only what lies in the scene's folder and is named by a setting for such files (`one_file::along`) goes when nobody was asked. The window lists all of them with
  ticks first, and a script names them in the command's `files`. When a new type of node reads files, its setting goes into `READS`.
- **A piece of a scene** (`scene/piece.rs`) is some objects with all they need: nodes, wires, collections, keys, outside files. Copy, paste and *Bring In from Scene* are this one thing. What comes in gets new ids, and all in the piece that pointed at the old ones
  points at the new ones, in expressions too. What was left behind is said.
- **`window` in the file** has how the scene was looked at: the camera, the frame, what is picked, rows of the scene list. Panels belong to the person, not to the scene. A window tells it with `Desk::keep`; it is no change and nothing to undo. A camera that no picture can come of is not taken: the view
  then shows everything. **`info`** has when the scene was made and saved, with how many objects. Never whose PC it was.
- **The person's own folders** (`core/folders.rs`, `core/home.rs`) have the scene that New starts with and the list of recent files. A test has none unless it asks for them.

## Objects

An object is a record of its own (`scene::Object`): the node that makes its shape, its place, its origin, its parent, locks, collections, and where it is seen. Several objects
can show one node, each with its own place and origin.

- **The place formula is written once,** in `scene/places.rs`. A point `p` of the shape stands at `parent * kept * (location + slant * rotation * scale * axes⁻¹ * (p - origin))`, with the
  delta added to the location and coming over rotation and scale. `kept` is the parent's inverse from the moment of parenting. `slant` holds what a rotation and a scale can't, such as what is left after unparenting from an unevenly scaled parent; nearly always there is none. It sits
  inside the location, so the location is always where the origin stands. Numbers are 64-bit, in meters and degrees, and stay as they were typed, also past 360 degrees and in the rotation's own mode.
- **An origin is set once and stays.** Set Origin changes origin and location (and, for turned axes, the rotation), never the shape, and only this object. What changes a parent's origin works the children's `kept` out anew. Nothing moves on screen.
- **Origins alone** (`core/commands/origins.rs`): `move_origin` and `rotate_origin` are tools of their own. With *Only Origins* (`Look::only_origins`, *D*) the keys and arrows of Move and Rotate begin them. That is of the window, not of the scene, so no scene opens with it on.
  They land on the held shapes too (`Among::Shapes`), since those stand still. Under uneven sizes no turn of the origin gives the wanted axes at once, so `seen_from` goes there in steps, to 1e-13.
- **An origin on what is picked** is worked out in a job through the `Twin`, as `set_origins` then needs it. In a hole it is the middle of the wall that is left (`Twin::axis`), not of the drill. A click in the view (`Aim::Origin`) asks for `set_origin` with what was landed on.
- **Following a part** (`core/follow.rs`, `nodes/follow.rs`). An object can go along with a face, an edge, a point or a hole of a solid in place of the whole object (*Follow a Face, Edge or Hole*, `follow_part`), and an origin with a part of its own shape (*Follow* in the strip after
  a click with Set Origin). In the file the object has `parent_type: "PART"` with `parent_part`, or `origin_part`. Both are an anchor, and beside it `frame`, where the part was last, in the shape's space; `center`, when the middle of a hole counts and not its wall; `moves`, when the shape has keys; and `lost` or
  `covered`. So whoever asks for places reads them, and no shape has to be worked out for it. Only with `moves` is the part found anew at each frame (`Moment::part`).
- After every command `follow::keep_up` looks at those whose shape is another one now (`Scene::followers`), within the same step to undo. A part is found in only those steps that its name speaks of (`field::Ground`), so a cut elsewhere costs nothing. **When the part is gone, what followed it stays where it was and says so; when it comes back, it is
  followed again.** When something else was cut away at that place, the thing goes on with the face and the panel says it. Steps that are not quick, such as sculpting, are left out: the shape before them counts. What makes another shape of the same thing (Apply, Join, Own Copy, copies) says so in `Edit::carried`, so nothing jumps.
- **A thing that cuts may stand on what it cuts,** but not go along with a part that it makes itself, such as the wall of its own hole: it would go on by as much again each time. `follow_part` refuses that in words, and one that comes to do it later stays where it is (`rides_itself`).
- Not yet: parts of meshes; an origin follows what commands change, not a shape with keys; while a shape is dragged that something follows, the view shows it the long way, as the scene has it.
- **A copy after a copy** (`core/commands/copies.rs`): `repeat_copy` reads the step from where the copies stand to what they were copied from
  (`State::copies`), so it holds after a move, turn or size made in between. *Repeat Last* (*Shift+R*) runs it as long as the moved copies are picked.
  `count` fills a row, a ring (`turn`, `about`) or a stair; `fill` and *Between* share the way instead of repeating it. All of one run is one step to undo.
- **Mirror** changes the place, never the shape: a straight object gets one size below 0 and no rotation (`put_at`). *Ctrl+M* shows the planes
  (`window/mirror.rs`) and waits for X, Y or Z.
- **In line and spread out** (`core/commands/lines.rs`) need the real ends of shapes, so they are worked out beside the scene like a drop and end
  in the same `put_down`. The view knows the ends (`FinishedShapes`, `window/drops.rs`). What hangs on an object counts as part of it.
- **Changes with a choice of whom:** *Only Places* (`only_places`) leaves turn and size of each object as they are, *Leave Children*
  (`only_parents`) works the children's `kept` out anew, so they stand still.
- **Parting** (`core/commands/separate.rs`). *What Was Joined* goes down to the last join; each part gets its own copy of the steps above it.
  *Loose Pieces* are found on a mesh of 200 cells (`nodes/loose.rs`), and of 800 where that shows thin things, but only to lay boxes between
  them: each new object is the exact shape in its own space, no two spaces share a spot, and the largest piece keeps all that is in none. So
  nothing is lost or made coarser, also what the mesh misses. What is too thin for 800 cells, and pieces that no flat cut parts, such as
  links of a chain, stay together, and it says so.
- **Center of mass and median** (`nodes/center.rs`) need the finished shape, so a job measures it and then asks for `set_origins`, the one step to undo. A shape is measured on a mesh of 160 cells along its longest side: on a cone the center is right to 0.2 mm in a meter. Every part weighs the same until materials come. A shape that doesn't close, has no points or goes on without end says so.
- **Apply** takes rotation and scale into the shape: into the numbers of a plain solid, else as a step: Transform for a turn with an even scale, Stretch (`field_stretch`, a type of our own) for one that is uneven, mirrored or leaning (`slant`). The points of geometry can't lean yet, and it says so; with several objects it does all or none. On a shape that others show too it refuses unless
  *Own Copy* is on. Cut, Join and Geometry to Origin change a shared shape for all who show it, and say how many.
- **Everything has an id, and its name is a label.** Ids of objects, nodes and collections never change, and everything points at ids. In an old file the old name is the id, so what we don't understand still points right after a rename. A new id is 128 bits of chance as `~` and 26 letters, which no old name can be. It is drawn
  before the command and handed to it as the input `new`; the ids of whatever else the command makes follow from it. So a command that is written down makes the same ids again. People and scripts may give a label wherever an object is asked for. Labels are unique, `Cube.001`.
- **An old "place" step becomes the object's place** (`scene/steps/old_app.rs`) only when nothing but this object uses it, it is the last step, its pivot has no keys, and no expression names it. Otherwise it stays a step of the shape. What else the file said about it stays with the object, under `from`. The origin of an old
  object is what the old app took: the middle of its box, worked out once and written down.
- **Where a scale is zero** the object isn't seen or hit, nothing divides by it, and Apply and parenting to it are refused. A negative one mirrors.
- **The view draws a shape once and places it by a matrix.** Rays go through the shape's own space, so uneven and negative scales need nothing special. An object without a shape is an empty: a few lines over the picture.
- **Whatever the card can't draw as a recipe is drawn from *levels*,** see [Levels of detail](#levels-of-detail): triangles, lines and dots, without colors of their own today.
- **What is picked** is a list of objects in the order they were picked, and the active one, which other tools go by. The nodes picked in the node editor are a list of their own. Points, edges and faces (`State::parts`) are picked with their object and let go with it. Picking is no undo step and has a short history of its own; undo puts back what was picked when the change was made.

## Lights

A light is an object that shows a node of the type `light` (`nodes/light.rs`), as a camera shows its node. So its keys, expressions, undo, parents, copies and scripts are those of everything else. It shines along the -Z of its object.

- **Settings that do nothing don't show:** `Scene::reads` says which ones the type of light reads, for the panel, the node card and the strip of the last step. Their values stay, so changing the type and back loses nothing. That is also why a sun has a *Strength* of its own, in watts for each square meter, beside the *Power* in watts.
- **`Light::at`** is the light at a moment, `Light::stands` the same where its object puts it. The object's scale sizes an area light and no other. A larger light is softer, not stronger, unless *Normalize* is off.
- **A new light** (`core/commands/lights.rs`) stands over the left shoulder of who looks, aimed at what is picked, or else at where they look. Distance, size and power go by how large that is and by the scene's exposure, so a white wall there is white, for a ring as for a hall. *Shift+T* aims it anew.
- **In the view** it is an `Empty` with its light in it. An area has its real size and a cone its real width.
- **The picture engine gets them** in `Parts::gathered`, from the lights a view or a render shows. A scene that has no light stands in one sun. As soon as it has one of its own, hidden or not, that sun is gone; the even sky stays until the world comes.
- **Who sees a light:** *Shadow* off lets its light through everything. *Camera* shows the light itself to the camera, and is off for a new one, as in Blender; the sun of a scene without lights is seen. *Diffuse*, *Glossy* and *Transmission* say how much of its light counts for what scatters it, for what shines (mirrors too) and for what lets it through: 1 is as in the world. With *Glossy* and *Transmission* at 0 no mirror and no glass shows it.
- **Not in assets:** nothing looks for a light or a camera there, so *Make an Asset* refuses a group with one that an object shows.
- **Lumens, candela, nits and lux** are ways to show and type the strength, and the file keeps watts whatever the unit (`Measure` in `nodes/light.rs`, `Unit::more` for the field). A watt of white light has 683 lumens, and a colored light counts as bright as it looks. Of a spot only what leaves the cone is counted. Each unit can be typed at any time: `800 lm`. What *Exposure* adds is on top.
- **Lamps of scenes from the old app** stay in `lighting.lights` as they are. Nothing reads them: such a scene stands in the sun of the program until somebody lights it here.

## Materials of objects

An object has one material: what it is made of, how that looks, and what lies on it. It is a record of the scene that objects name by its id, so many can share it and a new name changes nothing
(`scene/materials.rs`). The file has them in the graph, beside the nodes:

```json
"materials": {
  "~m1": {
    "label": "Painted Steel",
    "made_of": { "stuff": "steel", "density": 7850.0 },
    "look": { "model": "principled", "principled": { "base_color": [0.27, 0.28, 0.3], "metallic": 1.0, "roughness": 0.3 } },
    "finishes": [{ "id": "~f1", "label": "Worn", "look": { "principled": { "roughness": 0.55 } }, "where": {} }],
    "layers": [{ "id": "~l1", "material": "~m2", "thickness": 0.00008, "coverage": 1.0 }]
  }
},
"default_material": "~m1"
```

- **Made of:** `stuff` is a row of our own table of matter (`scene/matter.rs`), `density` is in kg/m³. The density is always written, so a better table never changes the weight in an old scene, and a person can type another. Strength, friction and the like come with stage 4 and are found by `stuff`; what a person types over them is written beside the density.
- **The look:** `model` says which model counts, and each model has its numbers in a group of its own, under its own names and in its own units: `principled` as the Principled BSDF of Blender 5.3, `openpbr` as OpenPBR 1.1. Neither is ever turned into the other, and going to the other and back loses nothing. Only a look that nobody has changed gets that of its stuff in the other model. Colors are linear. In a material's own look only what differs from the model's defaults is written, so **those defaults never change without a step** that writes the old ones down (`scene/tests/look-defaults.txt` holds them). A model that isn't known here stays in the file, is drawn with the usual look, and the panel says so. Nodes (piece 6) will name the node that gives a number beside it; the simple panel and the nodes write the same record. Numbers of a material have no keys or expressions yet; when they do, a key names the group too (`look.principled.roughness`) and so stays with its model.
- **Finishes** change the surface and never the weight or the strength. `look` has a group for each model as a material has, and only the one of the model that counts acts; when a finish has nothing for that model the panel has to say so. There a missing number means that it isn't changed, so **a finish also writes what is as the default**. `where` says where it lies, and an empty one means everywhere; what goes into it comes with the piece that draws it (17). The later one in the list is on top. These belong to the stuff and are shared; what has happened to one thing alone goes into a list of the same form on the object, which piece 17 lays on top.
- **Layers** are matter with a thickness, from below to above. Each names another material, whose made of, look and finishes count (its own layers don't), and that may use another model than what lies below. `thickness` is in meters. `coverage` is how much of the surface it covers, from 0 to 1, and never stands for thickness. A material used only as a layer is used. One whose material is gone is left out, and the panel has to say so. What is painted by hand belongs to the object and not to the material, because others share the material. Layers are kept and not drawn until piece 17; from then on they weigh too: area times thickness times coverage times their density.
- **More on a material:** `priority`, a whole number (which one wins where clear things reach into each other), `backface_culling`, `backface_culling_shadow`, `transparent_shadow` as in Blender, `keep`, `note`.
- **On an object:** `material`, an id. Without one, or when it is gone, the object has the scene's `default_material`, and without that the one of the program: plastic, with the look Blender gives a new material. `weigh` says how it is weighed: `SOLID` all through, `HOLLOW` with walls as thick as `wall` (meters), or `TYPED`, which is `weight` (kg). Only what is not as usual is written.
- **Its paint,** `paint` on the object, lies over the material and belongs to the object, not to the material (*Paint*, below). From the old app comes the paint that stood last behind a shape (*Paint Surface*).
- **Parts.** `field_material` still tags parts of a shape, by stuff. A tagged part always weighs what its tag says, and the object's material weighs the rest: what a part is made of is what the shape knows. It looks like its tag where the object names no material; one that is given a material looks like that all over, and the panel says which parts weigh otherwise. One mesh is of one thing: where a seam makes two parts into one body, that has the look of the first. Geometry says it by a text column on faces, `material`: the id or the name of a material of the scene, or a stuff. As with tags it counts where the object names no material, and goes along with copies. The picture engine makes a form of each part (`view/columns.rs`), so each has the numbers its own material reads; Solid doesn't show it. A material that a setting of any node names counts as used (`Scene::materials_in_nodes`), for what faces say is known only once they are worked out.
- **Weight** is volume times density, with the object's scale in it, and is never written down. `nodes::Measure` measures a shape with straight lines through it along three axes, so a sheet a tenth of a millimeter thin weighs right; the error is under half a percent for what we know the answer of. A shape that takes too many questions, such as thousands of thin walls in a row, is measured less exactly, and its weight then says "about". Faces that don't close have no inside, and say so. *Origin to Center of Mass (Volume)* uses the same densities.
- **Old scenes.** The step from form 2 makes a material of each different `look` of an object (a base material, with a color, a roughness and a metal of its own), and objects that looked the same share it. Its id comes from what it says, so a linked old scene has the same ones at every opening. Their colors were as seen on screen, in the sRGB curve, and become linear. A `look` that says something else stays as it is, on the object. If the shape says with *Physical Material* what it is made of, and says only one thing, the material is made of that. Without a look the old app drew shapes as clay and geometry as plastic, so clay is the `default_material` of a scene from the old app, and its geometry names plastic. Nodes stay as they are.
- **Copy and paste** bring materials along. The scene that takes them in goes on using its own where it has the very same one, layers compared by what they are made of, so pasting ten times makes no ten steels. What named no material gets one by name when the other scene's default is different, so it looks as it did.
- What isn't known in any of these groups stays and is written back.

## Materials by nodes

- **A look can come from nodes,** in the one graph all other nodes are in. The material names them, in the group `nodes` of its look: `"surface": "~n4.shader"` is all of the look, `"displacement"` the way the surface is moved, and the path of a number, as `"principled.roughness"`, that number alone. A node that is gone counts as if nothing was wired; so what takes a node's place in the graph (an asset, *Delete with Reconnect*, *Swap*) takes it here too, and a command that finds nothing for it says so (`Edit::fed_by`). The old app's *Material Output* on a shape moves its points; which look its faces get comes with piece 11.
- **A shader is what a wire carries** (`nodes::Shader`): surfaces that share the light, each with how much of it and its numbers by the names a look has; and light it gives, light it lets through, holes, what fills it, layers for the finals. Mixing and adding only change how much, so any depth of Mix Shader is a flat list, 24 surfaces at most. More is refused in words.
- **Every number is a formula** (`geometry::Formula`), the same that geometry nodes work with. So all value nodes work in materials without knowing of them. What a formula may read where a ray meets a surface is in `render::KNOWN`: the place, the ways it faces, the ray, the object, the camera. Attributes that no surface has count as 0, and `Material::lacks` names them.
- **What points, corners and faces say** goes to the card only for a material that asks for it (`view/columns.rs`): then the geometry itself is made into a form that has these numbers at each corner (`render::Form::with_columns`), not the view's levels of it. So one material can be there several times, once for each set of names that forms have, and what a node says where there is none (`attribute_or`) still counts. The tangent of the map `uv` is worked out as bakers do (`nodes::tangents`); pointiness, loose parts and the sides of triangles from the faces.
- **Nodes that send rays** (Ambient Occlusion, Bevel, Raycast, the sun's shadow, drawn lines) are one step in the words, `RAYS`, with one place in the program that follows a ray (`shaders/probes.slang`), or the program would be many times as long. They go through our own walk and count as looks. One that is alone, as of Raycast and for a shadow, looks into 16,384 boxes and then counts as if it met nothing; each of many into 1,024. Shadows and the first glance send none.
- **Textures with nothing wired in are read in the object's own space,** so a pattern goes along when the object moves. Blender takes its *Generated*, which stretches with the shape. *Position* and *Normal* stay those of the world, as there.
- **The card reads formulas as a list of words** that one program steps through; `shaders/formulas.slang` and the processor's `geometry::Evaluator` give the same numbers, and a test holds them together. Pictures whose materials have none are made with programs without that part (`FORMULAS` in `render/build.rs`), which costs them nothing. The same goes for shapes of many pieces, as smooth surfaces are, and for shapes with bevels (`PIECES`). And for the rays that some nodes send: they bring a whole walk into the bounce, which cost the room with 200 materials 17 to 19 % until it had a program of its own, for pictures where a material sends any (`PROBES`).
- **At each hit chance picks one surface of a mixture,** by how much light each may bring. Light given and let through is always counted. So a mixture costs what its dearest surface costs.
- **Bumps and displacement:** a height is read again a tenth of a pixel to the side in two ways, as Cycles does; the formula knows what reading beside means in every space (`beside` in `nodes/materials.rs`). *Displacement* as a setting of the material moves the surface for real (below, "A material can move").
- **What can't be drawn is said,** and the thing is pink. Nodes that aren't here yet, a value where a shader belongs, too many surfaces: `view::Parts::subject` gives the sentences.
- **Copies.** A copied material gets copies of its nodes, so a change shows nowhere else. A pasted one is the same as one that is there when their nodes do the same, wherever they lie. Cleaning up counts the nodes of a used material as used.
- **Ramps and curves are text in the file** (`nodes::Ramp`, `nodes::Curve`), and drawn by hand in the settings (`Kind::Drawn`, `ui/drawn.rs`). `nodes` alone knows how they read and what they give; the field gets places, colors and heights.
- **The eyedropper** (`ui/eyedropper.rs`, `app/screen.rs`) looks at the screen itself, so it sees any window. As long as it is on, a hook takes the mouse buttons before any window gets them. On Windows only. Saved colors are with the preferences.
- **Held to Blender:** `nodes/tests/shader-nodes.tsv` has every shader node of Blender 5.3 with what does its job here. `view/tests/like_cycles.rs` has what Cycles' nodes give on turned and scaled boxes, and what its shaders make of light; the scripts beside it make the numbers anew.

## Keys, time and constraints

- **Keys are kept in an action** (`scene::Action`), a record beside objects and nodes with an id of its own, never in the thing that moves. An action has channels, one for each setting or number of it, by a path that counts from the thing the action is used on: `location.x`, `constraints.c1.influence`. So one action can serve several, and its layers,
  mutes and later its strips have a place. A key stands at any frame, also between two or before 0, and holds any kind of value. A path to something we don't know is kept.
- **What a thing is at a frame** is worked out in one place, `scene::object_at` and `node_at`; the settings of nodes go through `nodes::setting_at`, where expressions come in too. Curves give the old app's numbers (`tests/old-app/answers/tables/keys.jsonl`), with its 15 in-betweens and its modifiers.
- **Tools see things as they are at the frame, and what they change becomes keys where there are keys** (`Edit::object`, `put_object`). So a tool needs to know nothing of time, and no typed or dragged number is lost at the next frame. Where there are no keys, nothing makes any. What must see the keys themselves uses `bare_object`.
- **Tools that write a place another way** (Apply, Set Origin, deltas) take its keys along (`core/remake.rs`), and check every frame. Where one amount for all keys is not enough, *A Key on Each Frame* does it; without that, or with an expression, the tool refuses and says so.
- **The frame belongs to Orrastra on this PC**, the same in all windows, and not to the scene: `Look::time`, handed to the scene's thread with `Desk::go_to`, and to each command as the input `frame`, so a command that is written down does the same again.
- **Playing keeps the clock.** When a frame takes longer to work out than it lasts, frames are left out, and the bar says how many the view came to show. It plays the scene's own range over and over.
  The view is asked for the next frame once the last one is seen, so each it shows is whole.
- **After a change to the scene, an object that is still the same one keeps its place** in the view, when that follows from its own settings alone (`Object::stands_alone`). A new way for an object to go by something else must be
  known there too; a test compares changed scenes with scenes just opened.
- **At another frame of the same scene only what can change is worked out** (`view::Parts::of`): the objects in `Scene::movers`, by their keys, expressions, parents, constraints and the nodes that carry them, shared out over the
  workers. A new way for an object to change with time goes in there, also a setting driven by the values of nodes once there is one, or it stands still while playing; a test compares played frames with frames jumped to. Of the shapes only those are waited for that are not the same at the frame, by `nodes::Outcome::frames`: a movement that is over (`scene::still_frames`) is not worked out again.
- **Constraints** (`scene::Constraint`) come after the parent, from first to last, in `scene/places.rs`. Each has an id that keys go by, and a target by id. What they do to a place is worked out from places alone, so jumping to a frame gives the same as playing to it; *Lag* and *Spring* look back over the frames before.
- **Pulling along what is near** (O-097): `move`, `rotate` and `scale` have *Pull Nearby Along* (O while the tool runs), *Reach* (the
  wheel) and *Falloff*. `commands/nearby.rs` says who goes along and how much of it each gets: by how far its origin is from the nearest picked one, as
  it stood before. What hangs together goes as one, by its topmost that is near; what holds the picked ones, what is hidden and what can't be picked
  stays. Where all origins stand is kept for the scene a drag began with, so each picture of it only compares distances. The
  reach is remembered, that it was on is not: far more could move than one sees.
- **A number that something else has a say in looks like it** (O-122): its field has an edge of a color of its own with an expression, with keys, and where a constraint puts another number in its stead. The last is found by trying (`Places::overruled`): when a little more and a little less of a number both change nothing, and do without
  the constraint, that one rules it. So an offset, a limit not reached yet and half an influence are free. What changes such a number (`Edit::put_object`) says which constraint is in the way.
- **A circle is refused in words** by the tool that would close it: whether by parents, targets or a parent that comes later. A file that holds one still opens, and those in it don't follow each other.
- **A parent can change over time**: a list on the object says from which frame which parent counts, each with its own `kept`, so nothing jumps.
- **Nodes that move things** (`field_move`, `geometry_move`) move the shape. What goes along with the object goes along with that too, and waits where *Hold Frames* holds the shape, as in the old app, also when the node is inside an asset: where one is on the way, places are asked of the opened scene (`scene/motion.rs`). `hold_frames` wants what comes in at another frame (`Sort::Held`), which is then in the key.

## Collections and the scene list

- **A collection is a record of its own** (`scene::Collection`): name, the collection it is in, switches, color. Objects say which collections they are in, and can be in several. What is in none is in the scene itself. Collections move nothing.
- **Switches add up.** An object is seen when its own switches let it and at least one of its collections does, with all that this one is in. So hiding a collection changes nothing in the objects, and showing it brings back the mix that was there. *In View* is for a while: H and Alt+H change it. *In Viewports* is for good, and
  Alt+H leaves it alone. *Include* off takes a collection out of everything. `core::hidden_by` says every reason why an object isn't seen, for the list, scripts and AI alike.
- **Isolating a collection** notes on it which others it switched, so the same again brings back exactly what was there. What is made in between stays on.
- **Tools leave hidden things alone,** and say so (`Command::in_view`). H unpicks what it hides; a switch in the list keeps what is picked, as people compare things that way. Over the scene list and in its menus a command works on all that is picked, because hidden things are in sight there. So do scripts. So do the settings, whose head says how many change together and how many
  of them are hidden.
- **Delete leaves what is locked** (not selectable), and says so. Being hidden or excluded is not being locked.
- **The active collection** is where new objects go. It is part of the state like what is picked: undo puts it back, and choosing one is no step.
- **The order by hand is the order of the tables** in the scene, which is also the order in the file. Nothing else has to be kept.
- **The rows are worked out by a job** (`core::Outliner`): once as a tree with everything open, then the rows for what is open and what the filter lets through. A drag changes objects at every moment but not the tree, so that is kept. The window draws only the rows in sight, and reads names and switches from the scene as it is now, so a click is seen before the job is done.
- **Which rows are open** is kept in the file, under `window`, and is no undo step.
- A thing that a broken file puts inside itself, or into something that isn't there, still has a row.

## Nodes

- One description a type: name, group, inputs, outputs, and settings with unit, limits, usual range, step, choices, help and default. The
  settings panel, search, Python, AI and checks read it. The 524 old types come from the table exported in stage 0; a type
  that Rust can work out adds a function. One it can't yet is shown with all its settings and marked "not here yet".

## Results

- **What runs through a wire** (`nodes::Data`) is a formula, a shape (a recipe), or geometry: points, faces and curves as columns. Everything counts in 64 bits.
- **A column is a list of blocks** of at most 65,536 rows. A node that changes one column shares the others. A **block** never changes and is known by the BLAKE3 of what is in it, so the same
  data is there once. See "Memory and disk".
- **A formula is data:** a short list of steps over columns. `value` wires carry one, not numbers, as in the old app and in Blender. One evaluator runs it over a block of rows, with 32-bit numbers like the old app, so a formula on a billion points needs memory for a few blocks.
  A number that goes into a vector or the other way round is changed on the way.
- **A type's function** (`nodes::NodeCode`) has a version and says what it reads besides settings and wires, and how much it holds: *quick* ones make formulas and shapes and touch no rows, *row by row* ones go block by block and work at any size, *whole* ones say beforehand how many bytes they
  need, and one that needs too many says so in words and doesn't begin. *Upstream* ones have what comes before them worked out themselves, as often as they want and with something given in
  place of a node: loops and groups. *Simulated* ones are only looked up here. The function gets what it declared and nothing else.
- **A result's key holds everything the result depends on**: the type, *the version of the code*, the settings at this frame, the keys of what is wired in and by which socket, whether it is muted, the frame if the type
  reads it, and what was given. The node's name is not in it, so two equal nodes share a result, and going back in undo finds the old one.
- So a correction to a node makes its old results old. A test keeps the sum of each type's answers beside its version (`nodes/tests/versions.txt`) and fails when one changes without the other.
- **A setting's value at a frame** comes through one place, `nodes::setting_at`. Keys and expressions go in there; it notes the nodes and objects an expression looks at, and a change to those asks again.
- **Whoever wants something says what and how urgent** (`Engine::want`): under the hand, in view, for a panel, ahead. Only what is wanted is worked out. The next want replaces the last: versions are compared by pointer, on a worker, and only
  new keys are worked out, on all cores. What nobody wants any more is stopped, except in a drag, where it may finish within 0.3 s, so that a slow node shows something under way.
- **One set of threads.** A big node hands out its blocks to the same workers and does pieces of itself, and of nothing else, while it waits, so nothing waits in a circle. One more thread takes only what is under the hand and one only the short jobs that keep the panels up, so neither waits for less urgent jobs to end. What draws and what takes input go before them (`gpu::go_first`), or with every core at work a picture would wait for its turn. The result is the same bytes whatever the number of threads.
- **Results come in one at a time.** What is not there yet shows the last one, marked as old. A box and the counts are kept beside a result, with a key of their own, and are read without loading it.
- **An object that changes together with its shape** (joined, cut, applied, made its own) is shown as it was until the new shape is there, and all others with it, for a tenth of a second at most. After that everything else goes on, and that object keeps the shape it had.
- **A node that fails** says why, on its card, in the sidebar and in the view's corner; what comes after it says which node it waits for. A mistake in our code fails the node, not the app. A type that is not here yet lets the first shape that comes in through unchanged where that is
  possible, and the view marks it.
- **Rows keep an id for life,** from the number they were born with. A join mixes in which input a row came from. Sorting and moving carry it along.

## Values and expressions

- **Formulas are built, not run.** A node of a value gives a longer formula, and only a node that writes a column or asks for one number runs it. The evaluator does each step once, works out what is the same
  everywhere beforehand, and gives 512 rows at a time to simple loops (`geometry/evaluator.rs`). Steps are plain sums, comparisons and choices, textures and other sums on a whole row (`RowMath`), and *looks*.
- **A look** (`Formula::look`) needs the whole geometry it is worked out on: what is nearest, a sum over all points, a way along edges. It gets that geometry (`Here`) and gives columns, and several outputs of one node share one look.
- **One reader for all that is typed** (`nodes/language`), with Python's grammar and number rules, for that is what old scenes hold: whole numbers stay whole, `7 // 2` is 3, round goes to the even one. An expression
  in a setting is a sum with one number as its answer (`Expression`: 64 bits, as Python has); Point Code and the Expression node become formulas (`PointCode`: 32 bits, on all rows). It only does sums: nothing in it can read
  a file, start a program or go on for ever. An expression has 2,000 letters at most, code 20,000, and a test throws made-up texts at both that must each end within 10 ms, with an answer or a reason.
- **An expression in a setting** (`nodes/expressions.rs`) belongs to one number, `size.x`, and stands on the value that number has without it, which it can use as `value`. All it reads, straight and through others, is gathered first
  and each thing worked out once, so a chain can be as long as it likes. What was read and worked out is kept for the last few scenes, known by `Scene::stamp`, which every change to nodes, wires, objects or actions makes a new one: the window asks for all objects at each picture. One that reads itself, or can't be worked out, gives way to the value it stands on, and its field says why. The command `set_expression` refuses circles.
- **What an expression reads is kept by id and shown by name** (`core/commands/expressions.rs`), so a new name breaks nothing. Where two have the same name, *Copy Link* on the setting gives the one that is meant.
- **In a number field** a leading `=` or `#` starts an expression. A plain sum becomes a number at once; one that uses the time, `value` or another setting is kept. A purple edge and a `=` mark a number that has one, a red edge and a warning sign one that is broken. Its angles are radians and its lengths meters, as in old scenes.
- **An `if` in Point Code** works out both sides and picks by row, so the same formula fits every point.
- **Noise and the other textures give the old app's numbers**, which are Blender's. Sines and roots come from `libm`, the same on every system.
- **Pictures, sounds and light profiles are read when a node is worked out,** and the sum of the file is in the key. Of a sound only the part around the asked second is read. A picture keeps as few bytes a dot as its file had.

## Points, curves and copies

- **A geometry** (`geometry::Geometry`) has points, corners, faces and itself as rows of columns. A face is closed; a curve is the same but open. Named groups are columns of yes and no, and names are columns of text.
- **Copies are points.** A geometry has a list of things, and the attribute `instance` of a point says for which of them it stands, `axes_x`, `axes_y`, `axes_z` how it is turned and sized: the old app's names. So what moves, sorts or deletes points does it to copies, a million copies cost a million points, and copies of copies work. A node that
  asks for its input with `Call::geometry` gets them as points and faces of their own; one that knows copies asks with `Call::with_copies`.
- **Ids of copies.** A scattered point's id comes from the seed and its number, a copy keeps the id of its point, and it stays through deleting, sorting and moving. A change made to one copy by hand is to hang on that id. The old Scatter deals all places anew when its count changes; so does ours, to give the same answers.
- **Chance** is NumPy's generator (`geometry/random.rs`), number for number, checked against what the old app drew. For many rows each block jumps to its own place in the row of numbers.
- **What is lost keeps its places.** An input whose name is `things` (`Socket::keeps_places`) gives what stands in places that something else made. When the node behind it is deleted, its wire stays and notes what it was called; when that node fails or is not here yet, the engine says so to the node after it (`Data::Lost`). A box
  stands in each place then, and the view writes the name beside the first. The next wire into that input takes the lost one's turn, so everything stands as before; *Disconnect* lets go of it.
- **In the view** faces are triangles, smooth where there are normals (`N`), open curves are lines, points that nothing uses are dots. Where such points have a number `radius`, as Blender's do, the picture engine draws balls of that many meters in their place (`pscale` stays the size of a copy on a point). Lines and dots are as wide wherever they are, and a click counts a few pixels beside them. A geometry that can't be read is not drawn, and the others are.
- **Whole at once.** Row by row nodes hold a few blocks at any size. Only a single face or curve goes whole: one curve through 200 million points takes 1.6 GB for a moment when points of it are deleted.

## Memory and disk

- **One budget for memory** (`store::Budget`), half of the PC's until the person sets another (`memory_limit`, a preference as `disk_limit` and `undo_memory`). A job that will hold much says so and is given a *share*, or it is not started; blocks have what is left. So nobody
  ever waits for memory inside a job, and nothing can lock up.
  - Once a big job waits for room, later ones that are not more urgent don't pass it.
  - A job that turns out to need more asks for it (`Bench::needs`). When there is none now, it ends, gives everything back and starts anew once there is that much. When there never is, it fails in words.
    One that asked for nothing at the start gets none while a job at least as urgent waits for room.
  - The pieces of a big node work under its share and never ask themselves.
  - **All that Orrastra holds counts, also what nobody gave a number for:** `memory::tidy` asks the allocator ten times a second, tells the budget what is held beside blocks and shares (`Budget::say_held`), and blocks give way to it, down to a quarter of the budget. Only the steps to undo stand beside it, with a limit of their own. Tests hold what is said to what is held, and the whole process to the budget and 300 MB. What the graphics driver takes in the process isn't ours and isn't counted.
  - Many workers that each hold much for a moment take a share for as many of them as fit in a quarter of the budget (`Job::share_holding`); the pieces wait for those, not for memory.
  - Memory comes from `mimalloc`, which keeps some of what is let go for the next. Windows' own is slow with pieces that come and go: workers waited for each other, and a dragged number showed a quarter to a fifteenth of the shapes. `memory::tidy` has it give back what is free, soon after work ends, and during it each time an eighth of the budget came free or the budget is full. It gives memory out in steps of 16 KB (`.cargo/config.toml`): with its usual 64 a block of 150 KB took 200, and a town at a limit of 32 GB held 43.
- **Blocks that were not used for longest go to the disk** and come back when somebody reads them.
- **The disk is a cache in the person's own folder** (`store/src/disk.rs`), 100 GB at most until they set another limit. Blocks go into *packs* of 64 MB at most, one after the other, each with its length and sum. A torn end costs its
  last block. Each Orrastra writes files of its own and reads those of all, so several share what they made. A small log beside the packs says which result a key stands for.
- **What took over a second to work out is kept there at once,** and what is slower to make than to read once the scene is left alone for two seconds. Of a linked scene the next opening reads only what is seen, so it is kept whatever its size. So it is there the next time, also after a crash. Formulas and shapes are never kept: they are made quicker than they are read.
- **When it is full** the pack goes that was not used for longest, whole. 15% of the drive, or 50 GB where that is less, stay free of what is only kept for later. Without that room nothing is kept for the next time, and Memory and Disk says so. What is needed right now may use more, down to the last 1 GB, because the other way is to stop working.
- **Anything there may be gone or wrong at any moment.** Files are never mapped and can be deleted while they are open, on Windows too. Each block is checked when it is read. One that is gone or damaged fails with `store::Lost`: its
  pack is thrown away, and the engine works out again all results that counted on it. Whoever reads results outside a node gives such an error to `Engine::mend`, and gets news when they are there again.
- **A full disk** is said in words by the node that found no room; nothing else happens, and it is tried again at the next change.
- **A result of a node** is written as a *record*: what it is made of, with sums in place of its blocks (`geometry/src/record.rs`).
## Levels of detail

- **Geometry is looked at as a tree of *patches*** (`crates/levels`). Each has the box around what it stands for, a mesh, and how far that mesh is from the real surface. The last ones of each branch are the geometry itself, 4,096 triangles at most; one above others
  has a mesh made from theirs, a quarter as fine. Copies are patches with a list of places, and what stands there has levels of its own. So a town costs its houses and its places, not their product, and from far away many copies in one patch are one plain mesh.
- **A plain mesh of a crowd is some of its copies, made larger** (`levels/make.rs`, `some_of`): evenly spread over the place, and together as wide as all were, so the ground stays as covered and the picture as bright. Making one mesh of all and then simplifying it loses what is small first, and the ground shines through. So the small loose pieces of one mesh, such as the leaves of an imported tree, are taken as a crowd too, where making the mesh simpler loses a tenth of its area (`Soup::loose`).
- **Levels are made once for each geometry,** in a job, a few patches at a time, whatever its size, and are blocks of the store: they count in the budget for memory and go to the disk like anything else. What took long to make is kept on the disk for the next time, once nothing has changed for 2 s. What a worker holds for a moment while it makes them is part of the job's share.
- **Where only points moved, the levels move along** (`levels/moved.rs`): a frame of a simulation, or a mesh under a hand. Finding out which triangles a coarse patch can do without takes nearly all of the time, and with the same faces the answer of the frame before is still good. Each point of a
  patch knows its row in the geometry, so it goes where that row went. How far a coarse patch is from the surface now is worked out from how the points right below it moved, so where the shape changed much, finer ones are drawn. The finest are the geometry itself, but a face of more than three corners keeps the way it was cut into triangles. Only while it plays or a hand drags: at rest they are made
  anew, and are as if nothing had moved. Where faces, or how many points there are, change from frame to frame, or points in one place part, each frame is made from scratch.
  While it plays that is done along with the objects (`Maker::at_once`): a frame that waits for the window three or four times in turn, once for each job, misses 24 a second at 60 pictures.
- **Which copies lie together depends only on their places,** and is remembered for the last few crowds of up to 8 million (`Maker::order`). A hand that drags a number changes how copies look far more often than where they are, and then only their patches are made anew.
- **The view draws what the camera can see** (`view/choose.rs`): patches outside the picture are left out, and one whose mesh is less than half a pixel from the real surface is drawn as it is. Else those it stands for are, once the card has them; until then the plainer one stays, so
  there is never a hole. What counts most in the picture comes first. Jobs read it, from the disk if need be, and lay it out where the card copies it from (`Pool::get_ready`), so whoever draws copies nothing and waits for no disk. At most 32 MB are on their way at a time.
- **A shape that changes stays as it was until the new one is all there** (`Settles::drawn`), and all that changed with it, for 3 seconds at most. The next one is then the newest there is; one that is on its way is finished first. Where both together find no room, the whole view gets coarser until they do. No picture of a drag shows a shape in part.
- **So that it follows the hand,** a changing shape of which more than 48 MB are missing comes plainer: the whole view alike, up to three pixels off (`SOON`). It stays so until the hand rests, so that it doesn't change back and forth.
- **What the card has of a shape that is gone** makes room first, but never what this picture needs: a hand that goes back gives the same shape again, in blocks of its own.
- **While the view moves or a shape changes** a mesh may be a pixel off. The rough picture that comes before each (`Viewer::draw_quickly`) has shapes as much plainer as its pixels are larger, three pixels off at most. The finer ones, and all pixels of a shape that changed, come after 0.15 s in which nothing at all moves, or after 3 s while a hand goes on: it soon asks for the next shape, and the view would flicker between rough and sharp. A changing shape that was drawn with fewer pixels goes on so, unless all of them are surely quick enough. When a picture with fewer pixels promised too much, the window remembers by how much (`ViewPen`), or it would go back and forth between two sizes.
- **Where a coarse patch meets a finer one** each has a *hem*: its edge goes on a little outward and down, by what it may be off, and closes the gap.
- **The card has a limit** (`store::CardMemory`): three quarters of what the driver says is free, or less if the person says so (`card_limit`), shared evenly by all windows. When a picture needs more, everything in it gets plainer, step by step, until it fits; Memory and Disk says so, and whether it was the limit or the card itself (`store::Short`). Where only the number of triangles or draws that stay quick stops finer patches, it says that, and that there is room. Patches of a shape that nobody has any more make room before a new piece of the card's memory is taken. When enough is free, but only in gaps that are too small, what lies there is moved together (`Pool::gather`), by way of up to 16 MB beside the limit for a moment. The memory is taken 16 MB at a time, the last piece as large as the limit leaves; when the limit drops, the smallest piece that is enough goes, so with a limit of a few of them a small drop can cost a step or two of detail for a moment. At rest the picture is the same whatever the camera did before.
- **A click asks the geometry itself,** never a plainer stand-in (`view/meet.rs`).

## Linked scenes, and working in a part of a scene

- **A linked scene is a node** (`linked_scene`, `nodes/linked.rs`): another scene file, used as one object. What comes out is one geometry with a copy for each object in it, so a district that is linked a hundred times is there once. Its results come from the cache. When they aren't there, a worker loads its recipe, one linked scene at a time, works it out and lets the recipe go.
- **A simulation in a linked scene** shows what it begins with, and behind that a box: its frames lie beside its own scene, and only that one makes them. The way to read them there comes with the solvers.
- **A linked file that changed is noticed** by its date and size, then by its sum. One that went elsewhere together with the scene is found beside it. Files are looked at when nothing in the scene has changed for 2 s. A circle of links is refused in words. References of the old app open as linked scenes and keep the original record (`scene/outside.rs`, `beside`); an animated one stays "not here yet". Packing and collecting take linked scenes along with all they use.
- **One copy can be different** (`change_copy`, `geometry/one_copy.rs`): moved, turned, sized, given another material or hidden. It is a node behind the others, so the source stays as it is, each change is listed in the side panel, and each can go again. It names the copy by its ids from the outside in, `12/7`: copy 7 in copy 12. Only the copies on that way are made anew.
- **Unloaded is not deleted** (`Object::unloaded`): an object that isn't loaded keeps its record and its box. The view draws the box with the name and works out none of its shape. Renders, constraints, exports and whatever is made of it still have it, and tools that work on all say that some aren't loaded. *Unload* measures the box beside the window and then asks for `set_unloaded`, which is the change.
- **A town to measure with** (`core/town.rs`, *File > Town*): districts as linked scenes, always the same for the same numbers. The larger tests write one instead of keeping one.

## Model files

- **A model file is a node** (`file_geometry`, `nodes/models.rs`), and *File > Import Model* or a file dropped on the window makes an object that shows it. The file stays where it is, and what is changed in it shows here, as with a linked scene. Its triangles stay triangles; our own shapes are not made from them.
- **`exchange` reads it.** `Model::open` looks only at what is in the file; `Model::read` then hands out points and faces one piece at a time, read from the disk when they are wanted. So far it reads glTF (`.glb`, and `.gltf` with its numbers beside it). A new kind of file goes in there and into `ENDINGS`; menu, dropping and node follow.
- **What comes out is in meters with Z up,** and nothing is inside out: a mirrored part has its corners turned around. Faces carry `name`, `file`, `file_material` and `Cd`, corners `N` and, where the file has any, `uv`.
- **It counts as moving only while what is chosen of it moves** (`Reads::Model`): before its first frame, after its last one and for parts that stand still, one result serves all frames.
- **Importing reads the whole file first.** One that is cut short or damaged says so and leaves the scene as it was. What is in the file and not shown is said afterwards.
- **A file is not trusted.** All lengths are checked before anything is made that long, and a `.gltf` gets only files in its own folder.
- Not yet: its materials and pictures on the object, its tree as objects, and the `.bin` beside a `.gltf` when a scene is packed or collected.

## Shapes

- **A shape is a recipe** (`field::Shape`): solids, sweeps, smooth surfaces, joins of joins with their seams, and changes of a whole shape (offset, shell, mirror, copies, bends, reliefs, any matrix). It never changes, and what two shapes have in common is there once. There can be any number of steps, one after
  the other or in each other: a test asks one of 10,000. What stops is only the question, in words, when a shape is made of itself so often in one place that an answer would take minutes.
- **A `Gauge` answers questions about it,** in 64 bits: how far, where a ray meets it, whose surface that is. It is made once and shared; each thread asks through a `Probe` of its own.
- **A distance is never more than the true one,** so no ray jumps through a wall. A bend or a seam makes the plain value wrong in both directions. So the gauge also knows between which values everything within a ball lies, and takes the largest ball that the surface surely stays out of. A box that surely holds the shape helps from far away. Where a tube turns sharply its outline goes around the stop, so no notch is left there.
  `field/tests/gauge.rs` puts together thousands of chance shapes out of nearly everything there is, and looks for a place on the other side of the surface that is nearer than the distance.
- **One tolerance.** Two surfaces are the same when they are less than 1e-9 of the shape's size apart: that is where a ray stops, for clicks, measuring and meshes alike. A hull of 200 m with a groove of 2 mm, or a screw of 2 mm, is as exact as a cube of one meter, also 5 km from the middle. The card works in 32 bits around the middle of each solid piece: 0.01 mm at 100 m.
- **A face has a name that lasts** (`field::Face`): the id of the node that made it, which of its solids, which side, and the steps that copied it. A side is `+x` to `-z`, `wall` for a round one, or `s` and the id of the point of the outline where it starts; a point is `[x, y]` or `[x, y, "id"]`, and one without an id goes by its number, as in old files. A copy goes by its number in the step,
  one on a point by the id of that point; the first of a row goes without. So a bevel, paint, a bone's weight or a joint hangs on a face and a place in that solid's own axes, and stays there when steps, copies or points are added elsewhere. An edge is its two faces, the upright one of a drawn outline the outline's point (`p` and its id).
- **Points and edges are never stored** (`field::Twin`). They are worked out where the pointer is, from the sides of the solids near it (`gauge/routes.rs` finds these), on a twin of the shape with all seams at 0. Chance parts with a truth of their own check it: `field/tests/handles.rs`. The rules for names are in [STAGE4.md](STAGE4.md), *Its joints*.
- **A cut stays open under an offset** (`Shape::with_mouths`). What is cut out begins a little over its face, and the plain value in the air there is the distance to that end, so an offset would lay a lid over the mouth. So solids that cut say how much air is past each of their ends (`Ends::Open`; holes that are turned round their axis and the threads in them have it beside their numbers), and the steps Offset and Shell make them longer first, by no more than that. An end that lies under something anywhere, like that of a cut beside a wall that goes under its foot, has none: there the lid stays. Walls that lean go on as they did, and for a cut laid around a round wall the air is measured out from the wall at each place.
- **A bevel on a picked edge is a solid of its own** (`field::Bevel`), cut off along an outside edge and filled in along an inside one: the space between the two walls and the round, which is that of a ball touching both at whatever angle they meet, or the flat. So it is drawn, clicked and measured like any other solid, by one formula in `bevel.rs` and `bevel.slang`.
  - It is much code, and shapes without one don't pay for it: the Solid view has each program twice (`<let BEVELS>` in `field.slang`, `Body::bevel`), and the picture engine has them only in the programs with `PIECES`, outside of the lists that are SIMPLE.
  - `Recipe::scale` makes a recipe larger or smaller. Rows of a bevel hold ways and counts beside lengths, so nothing else may multiply `points`.
  - `Twin::bevels` finds the whole edge from its name, both halves of one that was cut apart, and the size at places along it (`BevelStop`). A wall across from the edge that is too near holds the size back there, sloping gently, and it says so (`Bevel::held_to`). So does the end of a wall it stands on: where the place its ball touches would run off a low step, a narrow rim or into a round that is there, or where another bevel needs the same wall. What can't be beveled says why (`Unbeveled`): an edge between walls that bend is one such, and one whose solid or step has as large a round there already is another. An edge shorter than five sizes has the same size all along.
  - Each end knows the third wall there and the bevels of the other two edges of that corner (`Corner`). Every bevel of a corner works out the same finished corner, so they fit whichever was made first: a ball, a flat triangle, or the smaller rolling over the larger.
  - Where more walls come together than those formulas know, an end would stand in the open as a slab or a slot. So thousands of places around each end are looked at (`stands_open`): where the bevel shows a wall that is not its round or flat, its end gets half as large, and half again, and at last goes down to nothing. One that still stands in the open is left out, with its reason. That takes milliseconds for each end, so a corner that the formulas are made for, three flat walls with nothing else near, is not looked at (`is_plain`).
  - It goes a little past the walls it cuts. If it ended just at them, a skin without thickness would stay and rays would stop there. How far follows from how deep the bevel lies there (`over_round`): the same everywhere, and it would cut a slot into what stands beside the edge. So just past the wall its value turns around at once. Who asks which way the surface faces from places that far beside it says so first (`to_sides` in `bevel.slang`), or a light line shows along the round.
  - An offset or a shell moves its walls, and `over` lets it reach as much farther past them.
  - The step *Bevel Edges* has all edges of one pick, by name. An edge is in one step only; the command takes it out of the others. The step sees the shape as it finds it: a cut that comes later beside a bevel holds nothing back.
- **What the card can't draw as a recipe gets a mesh** (`view/making.rs` says which, `view/surfaces.rs` makes them), until the view is drawn by the picture engine, which draws every shape that has a formula itself. In the view the card draws solids, round ones, tubes, their copies, and joins with sharp, round and chamfered seams, up to 128 steps in one piece. All else goes through a mesh: at once a rough one of 32 cells
  along the longest side, 128 when the hand lets go, up to 320 when something small is in it. **A detail smaller than a 320th of such a shape can be missing in the picture**, never in a click, which asks the shape itself. Of a shape without an end 50 m to each side are shown.
- **A mesh** (`field/mesh.rs`) has one point in each cell that the surface goes through, put where the faces around it meet, so edges and corners stay sharp. Shape to Mesh is the same.
- **Filters** (fillet, chamfer, smooth and the like of a finished shape) keep distances in tiles, only near the surface, because no formula describes them.
- **What a brush left** is kept in such tiles too (`Within::Blend`). Each corner has a value and a weight, and the shape becomes `(1 - weight) * shape + value`: at weight 0 the value is a difference to the recipe, which stays exact below it, and at 1 the whole distance, for places where an edge of
  the recipe passes through what was sculpted. Several lists have cells of unlike sizes, never two in one place. A copy of `Tiles` shares all of them, a changed copy those that stayed, so undo and the card need only the few that are new. A ray goes through them cell by cell and learns from the corners of each how far it may go there (`in_cell` in recipe.slang): where a weight runs out within one cell, next to a step that isn't sculpted, the value is far steeper than anywhere else, and one bound for all of them had every ray creep.

## Groups, assets and zones

- **A group is only a look** (`scene/groups.rs`). The graph stays flat: a node says which group it is in, and nothing that works nodes out knows of groups. So making or opening one changes no result. Files hold them as "nets", as the old app did.
- **An asset is a type of node made of nodes.** The scene holds every version that it uses. Before anything is worked out, each node of such a type is opened up into the nodes inside (`scene::Opened`); the node itself lets through what they made. Opening it in the editor turns it into a group for a while,
  *Save Asset* makes the next version of it, and all its nodes go to that version. One that holds itself is refused, and so is one that opens into more than 100,000 nodes. Making or saving one never changes what an object shows: what is shown comes out first, wires keep their order (`Asset::wires_inside`), and when objects show different nodes of the group, or a node outside stands between two inside, it is refused. 
  Whoever is wired to an output goes by the node inside that gives it (`Plan::comes`, `Plan::source`), so what its other outputs hang on neither holds it up nor breaks it. Keys on a setting of an asset drive the node inside that has it (`Asset::inside`); the keys of nodes inside are actions of the asset. `core/tests/groups.rs` tries that with random graphs.
- **A step that names faces follows what made them into an asset and out again,** under the name it has from outside, `shelf/board` (`rename_parts`). Steps inside that name only what is inside keep that to themselves, so every node of the type has it; one that names something outside shows it on the card, where copies can say something else.
- **An expression doesn't look through the edge of an asset.** Saving one shows what has to cross it as settings on its card: those that something outside reads, and those whose own expression reads something outside, which then stands on the card. Names are changed to match, and back when it is opened. In `scene::Opened` a node inside reads what the card's expression comes to.
- **A zone** (`nodes/zones.rs`) is a start and an end. The end is of the sort *upstream*: it has what lies between them worked out once for each piece, or many times, all in its own job. Runs for equal pieces are one result. 100,000 runs at most for *For Each*. What each run made is kept like any result, for as long as there is room; its size counts with what a small geometry takes beside its blocks. A node in between that is looked at by itself shows the first run.
- **An order or a panel of a group's inputs** is the order of `params` and `sockets` in the file. What we don't know there stays, so named panels (stage 4) have a place.

## Simulations

A simulation is a start, an end, and nodes between them that take what it was and give what it is a moment later. Solvers come in stage 5, through the same door: a node that reads `Reads::World`. For now there are *Step Particles* and *Push Apart*, small ones to try it all with.

- **Those that feel each other are one world** (`nodes/world.rs`). A world has one clock, and in each pass everyone goes by where everyone was a pass before, so no order counts and no wire makes a loop. A simulation without a node that feels others is a world of its own: what it does never hangs on another.
- **The window's process never steps one.** The end is of the sort *simulated*: its key is worked out here, and its frame is looked up. When the frame is not there, the engine writes a *wish* and the node says it waits.
- **Each frame has a key of its own,** made from the key of the one before and all that came in since: settings, wires, the versions of the code. So a key set at frame 100 leaves 1 to 99, undo finds the old frames again, and another setting never shows an old frame. What comes in is read at the moments of the passes and at no other.
  A second key without the versions of the code finds what an older Orrastra made: it still plays, and is marked as such.
- **One thread decides what is simulated** (`core/simulations.rs`). What somebody looks at starts by itself once the scene has rested for a quarter of a second. *Simulate* and *Bake* do the whole range, come first, and go on when the scene changes. What was asked for goes on after the scene is saved elsewhere, and a bake that waits stays one. *Stop* means that nothing starts by itself until the next *Simulate*. A process that ends three times in a row without a new frame is given up, in words.
- **The worker** (`core/worker.rs`) is this same program, started with `--simulate`, behind the others in line at the processor, with a quarter of the memory limit handed to it as a share. It gets one request, tells of each frame in a line, and when the line to it closes it saves how to go on and ends. So it does that too when the app is killed, and takes 20 seconds at most.
- **Two records** (`nodes/runs.rs`). A *frame* is what is seen, and names its run, its take, whose it is, and the version that made it. A *state* is all that is needed to go on, hidden values too; one is written every 4 seconds, between two passes as well, and only the last few stay. The next worker goes on from the newest of either that can be read whole, and makes the same bytes.
  `app/tests/simulated.rs` kills worker and program at ten moments and compares every frame. The same bytes are promised on one PC and one build.
- **These records outlive the program that wrote them.** Whoever changes one gives it another number and keeps reading the old. `nodes/tests/runs` holds a small run of each form.
- **Frames are kept, not cached** (`store/shelf.rs`): in `shot.orrastra.data/runs` beside the scene, in the session's folder until it is saved. Nothing there goes by itself but the frames of a closed session that was never saved. *Delete Simulated Frames* asks first and leaves bakes that the scene, its file, an older version or a step of undo names; while another Orrastra has the scene open it is refused (all who read there hold the file `held`). Save As hands the files on without copying where the drive can. Right after a scene is opened its frames can't be looked up yet, and a frame that isn't found says nothing then: who reads frames without a window or for a script waits (`Desk::wait_for_frames`).
- **A bake** is a list of frames under its own sum, and the end names it (`baked`). It plays whatever changes in the scene, until *Free Bake*. *Free Bake* and undo delete nothing.
- **Rows have ids for life,** also those born in a step (`Step::ids_before`), so what hangs on a particle stays with it.
- **Left on the drive** is 1 GB at least: then a simulation stops and says so.
- **From the menus alone:** *Add > Zone > simulation* with an object picked puts both ends between the object and what it shows, and a step that works on a world (`Reads::Step`, `Reads::World`) then goes inside, before the end.

## The node editor

- **Only cards that changed are drawn anew.** `Ui::kept` keeps what a card drew, and `Ui::draw_kept` puts it there again while nobody does anything on it. All that a card shows is in `Shows` (window/nodes/cards.rs): what a card newly shows goes in there too, or it is seen late. Cards with keys, expressions or names of objects are drawn for each picture, and so is every card while a screen reader listens. What lies wholly under another card is left out: old scenes have hundreds of cards in one heap. The wires are kept as one drawing.
- **Everything about a node is on its card:** its settings, to change there with the same fields as in the sidebar (`Inside::setting`), then what it made, what it added or changed, how long it took, and a small picture for those that have it switched on. Long ones fold their less used settings away. The sidebar shows the same once more.
- **Two parts.** `core::Canvas` is where every card, plug, wire, frame and note lies, worked out by a job for each version; what didn't change is taken from the last one. When only settings are others, as in a drag, only their nodes are looked at. `window/nodes` draws it and takes the hand.
- **One look at every zoom.** A card is its body and its colored head, near and far. Below 45% its words are lines, below 25% fields go, and below 15%, or with more than 1,500 cards on screen, all is drawn from a `Sheet` that a job made once, so moving costs the same for ten cards as for 50,000. Below 3% wires that lie on each other are one.
- **What cards tell comes from the engine** (`window/nodes/info.rs`), asked for under the name "cards" and only for those on screen, 200 at most. A value that differs from point to point is worked out on the first 4,096 points of the geometry it ends up on; one that has to look at more than its own point only says that it varies. Small pictures are drawn by a job without the graphics card (`view/small.rs`).
- **One gesture is one step to undo.** Everything the hand does to the graph is a command with the number of its drag: the card dropped on a wire is `move_nodes`, replaced by `insert_node` when it is let go. Escape is `Desk::take_back`.
- **Who takes a press first:** what is held, then the overview, then the fields on the cards, then the canvas.
- **Each node editor has its own place, zoom and open group** (`window::Nodes`, kept per panel). What they share is in `window::Canvases`: the node on show, *Auto*, and what is asked of the engine, because it has one list "cards" for all of them.
- **A tag over a card says which object shows it** (`window/nodes/shown.rs`), and "Not shown yet" stands over the end of a chain when the object shows a node before it: a click has the object show it (`show_node`). Tags are found once for each version, for the cards on screen.
- **Screen readers hear a card's name and type.** Its id is only the author id, which tests find cards by.
- **A lost input keeps its place:** where a copy's thing was deleted, its line says what is gone, and the next wire goes there.
- **A preview belongs to the sitting.** The view gets a copy of the scene in which the objects that hang on the node show it instead. The scene itself, and so what is saved and rendered, stays as it is.
- **With Auto off** the engine is not asked, and cards and view show how things were until *Update*.
- **What expressions and settings look at follows.** Copies look at the copies; deleting a node says who will miss it.

## The step list

- **A step is a node, and nothing else is written down.** `core::Steps` reads the graph below an object's shape as a list: the steps one after the other along the wire that brings each what it changes (`main_wire`), first to last, and under a step what goes into it from beside, such as the cylinder that is cut out. So every scene of the old app opens in it, and the node editor, scripts and the list always agree.
- **What a step hangs on is asked before anything moves** (`Steps::hang`): a face named in its settings (`{"shape": id, "face": …}`, wherever it stands in them), or a wire from a step before it. `Steps::goes_after` is the one rule for the hand and for `move_steps`: the list shows its answer while a step is still held, and never lets go of one where it can't go. Edges of zones stay where they are.
- **Deleting** joins what is left, and takes along only what nothing else uses. What hung on the deleted step stays where it was, and the message says so.
- **Copied to another object,** a step goes on the same face there: a face of the first Box becomes that of the other shape's first Box, counted from the start, because the end is where shapes differ. What stands at a place of its own keeps it from the origin; of what goes into the step from beside, that is where its last turn or stretch puts it. What finds no such face, or has no place to move, is said.
- **With a list on screen, a step that is picked shows in the settings of its object,** before all else (`Inside::is_at_step`). Without one the node editor works as before: a node picked by itself shows by itself.
- **From the view to the step:** a click on an object asks its solids in a job which of them made the face there (`find_step`), and the list marks that row and goes to it. It picks nothing, so a click in the view still means the object.

## When a result is "the same"

As the old app's, for data and nodes. For pictures it is still open.

- Counts, order, kinds, names, text, whole numbers, on and off: equal.
- Numbers: within 0.00001 of the biggest value in their column, and places also within 0.01 mm, or 0.000001 of their own size where that is more, so one huge value hides nothing. The old answers hold 7 digits and the old app mostly worked in 32 bits.
- Shapes: the surface within 0.01 mm, or 0.00001 of the size where that is more; inside is inside. Far from the surface a distance is a guide, and only its sign counts.

`nodes/tests/answers.rs` checks nodes, `view/tests/picture.rs` shapes.

## Commands: the one list of tools

- **A command is data:** a name plus inputs, described like node settings. The same command on the same state always gives the same new state. It may not look at the
  clock, chance, files or the window; what it needs from there comes as an input. A test writes every command to
  bytes and back, and replays a list of them to the same state.
- That record is what goes to Python and AI and back, what a log of an AI's work shows, and what a recorded session for measuring is made of.
- What does something outside the scene is asked for by name in the same list, but marked as such and never replayed: opening, saving, running a script, quitting, what the window shows.
  The scene a file held then arrives as an ordinary change.
- A command also has search words, one line of help, keys, where it applies, its place in the menus, and a check that says **why not** in words.
- Menus, search, keys, the tool column, right-click, Python and AI are all made from that list. There is nothing else to add a tool
  to, and no way to make one that can't be reached. A test fails for a command with no place on screen.
- **Tools that are dragged** (moving, turning, the cutter) are in `tools`. One use of a tool is a plain value: it takes the input described above, holds what the drag has so far, and gives
  a command with the drag's gesture number. The window, scripts and tests drive the very same tool.
- What a command asks of the panels and windows, it puts in `Look::arrange`; the window does it with the panel that was last under the mouse.
- Old command names stay where they fit, so old scripts mostly read the same.

- **What is added has a place to go** (`core::commands::steps`). `adding` says what a type of node is for what is picked: a *step* goes on the wire to the end of what the object shows, and the object shows it (`add_step`); what makes a shape from nothing becomes an object (`add_object`); the rest lies loose in the node editor, and a message says so. The search, the Add menu and assets go by it everywhere but in the node editor, where a node is just added. Objects that share the shape all show the step. Where the types don't fit, it is refused with the node to add first.

## Settings and numbers

A node, an object and the scene's units describe their settings the same way (`scene::Setting`): name, help, unit, range, default. The panel (`window/side.rs`), forms, scripts
and checks read only that, so a new setting shows with no code of its own. Two commands change them, `set_object_param` and `set_node_param` (`core/commands/settings.rs`):

- `param` is a setting, one number of it (`location.x`), or a list. One number never sends the others along, so X and Y typed in quick order both stay.
- `how` is `set`, `add`, `times` or `default`. `add` and `times` start from each object's own value.
- `object` can be a list; for a node, `objects` says in whose shapes the same step changes too: same type, same place among those of its type (`WhichStep`). The panel always
  names the objects, so a pick that changes meanwhile doesn't matter. All of it is one step to undo. What is locked or has keys is left out, and the person is told; one object alone refuses.

A **lock** on a setting is kept in the record, under `locked`. A script passes it with `override`. The **dimensions** are no setting in the file: they are read from the shape's box
and written as scale. Which settings **differ** among many objects is worked out by a job (`window/same.rs`), a moment behind.

**Numbers** (`ui/number.rs`) change nothing themselves. They give a `Change`: what the person wants, and the number of the gesture. Changes of one gesture replace each other and make
one undo step; giving up is `Desk::take_back`. A field that was opened and not touched gives nothing, so the digits behind the rounded ones stay. A drag down over other numbers of the
same group takes them along; press and hold opens the ladder of steps.

**Typing** (`ui/reckon.rs`) reads units as whole fractions, so 5 mm is exactly 0.005. It never guesses: what could mean two things (`1,000`) or has a unit of another kind is refused in
words, the text stays to be mended, and while a sum is typed its result shows beside it. Files hold meters and degrees; `scene::Units` says what is shown.

**Colors** (`ui/color.rs`) are kept linear and picked as they look on screen. One visit to the picker is one undo step.

## Preferences and keys

What belongs to the person and not to a scene (`core/preferences.rs`): how Orrastra behaves, their keys, their favorites, what search found last. Nothing in it changes what is in a scene.

- **A new preference is one entry in `preferences()`**: a `scene::Setting`, its section and search words. The page, search, reset, export and the file need no more. Read it with `desk.preferences()`.
- The file is `preferences.json` in the person's folder (`core::Folders`), and holds only what differs from what comes with Orrastra. What a newer version wrote stays. Changes count at once; a job writes only
  them into the file as it is then, under a lock (`preferences.lock`, which stays), so two running copies keep each other's. A value that doesn't fit falls back alone; a file that can't be read is kept beside it. The person is told.
- **Keys** are kept by the command's id, all keys of a changed command together. An empty one is a place that was taken away, so the third key stays the third. The person's keys win: a key that comes
  with a newer version and is taken already is left out. Whatever shows a key asks `Preferences::key`, never `Command::keys`.
- A chosen graphics card that is gone or can't draw never stops the start: the best one draws, and the person is told.
- `ORRASTRA_HOME` puts all folders elsewhere. `--factory` starts without the preferences and panels of the person and writes none; the speed trial does that too.

**The page** (`window/preferences.rs`) stands in place of the scene, so menus, number fields and questions work on it as anywhere. Keys that mean the scene do nothing meanwhile (`stays`); a tool from a menu leaves the page first.
Only one thing can be open over the window (`Ui::open`), so a menu that leads to a question is closed by it.

**Menus** are all `Inside::menu_with`: groups of commands. One that is longer than the window goes on in columns, a group stays together. A right click on any line or tool button opens the menu about the command itself: favorite, key, help. A pie (`Ui::pie`) is up to eight of them; the same way always gives the same one. The ring (`tools::Ring`, *Add Ring*) is a pie with a row below it of what was used last.

**What a person is told** goes through `Desk::tell`, with a green check mark for what was done, or `Desk::note` for what only is to be known. It shows for as long as it takes to read twice, and the last 200 stay in Help > Messages. Errors are counted in the bottom bar until that list is opened. F1 shows the tooltip of what is under the
mouse as a box, so whoever writes a good tooltip has written the help.

## Jobs

A name, a stop flag and a key. Progress comes with the first job that can tell how far it is. Starting one with a key that is running stops the older one, which is how an edit cancels work it made
pointless. Each has an urgency, which may rise while it waits. A job never changes the scene: it hands its result to the scene thread. The window lists what runs
longer than a moment, with a stop button.

## What panels read

Anything that grows with the scene (the object list, node positions and wires, search entries) is worked out by a job and published like the state.
It goes over the whole scene, which keeps up with a drag at 50,000 nodes, and keeps the cards that did not change. The window touches only rows and cards it shows.

## Panels and windows

- **A window is a tree of areas** (`window/layout.rs`): one panel, or two areas with a border. The main window has a tree for each workspace. A window beside it has one of its own, stays when the
  workspace changes, and has no bars. Closing it brings its panel back to where it came from; a hidden panel stands there meanwhile.
- **A panel has an id that is never given twice.** What an editor remembers in one panel (place, search, pin) is kept under it (`Kept`) and put in place while that panel is drawn, so two node editors don't
  know of each other. A new thing an editor remembers goes there. Ids of the toolkit are the panel's own too (`Ui::ids_of`): the same button in two panels is two buttons.
  What lies over the whole window (search, forms, choosing a collection) is of no panel and is kept in `Inside` itself.
  The 3D views are the exception: they are in `core::Look`, by the panel's id, as commands and the scene's file need them. The person is in one of them at a time,
  in whatever window, and that one has the hand. A scene from another PC, where the panels have other ids, gives its views to the panels that are there (`views_find_panels`).
- **The layout belongs to the person at this PC,** not to the scene: `layout.json` in their local folder (`core::Folders`), written by a job a second after the last change and at the end. A file that can't be
  read or is of a newer Orrastra gives the usual layout and a message, and is kept as `layout.old.json`. `--factory` leaves the file alone. A saved place counts only as far as it is on a screen that is there.
- **Every window on the desktop has a painter and a card of its own,** opened on another thread; the main one too, so the window's thread waits for no driver. One that can't be drawn gives its panels back.
- **How large everything is, the colors and reduced motion** are preferences, like all else a person chooses. The commands in the Window menu set the same ones.
- **Colors go by the names of the dark theme** (`ui/theme.rs`) and are changed to those of the other themes when a frame goes to the card. What lies over the 3D view keeps the dark ones. A test holds text to 4.5 : 1 and marks to 3 : 1 in each.
- Size is one number on top of the screen's own scale. It changes how many pixels a point has, so all of it follows: text, hands, node cards.
- What takes more room than there is folds into one button (menus), one list (workspaces) or scrolls. Nothing is cut off without a way to it.

## Python: processes of its own

The plan says "inside the app on its own thread, can be stopped at any time". The second half is not possible inside: a script stuck in a C library, or one
that catches every error, can't be stopped without taking the app along, and a crash in NumPy or an AI library would be ours. So Python
runs as a child process, plain CPython shipped beside the app, that sees the scene only through commands and questions over a pipe.

- *Stop* asks first and ends the process after a second, with every program the script started. They also go when Orrastra crashes: on Windows
  through a job object, elsewhere because the process sees its pipe close.
- **A script works on one version.** What it reads doesn't shift under it, its commands build on that version, and the
  whole script is put in as one swap and one undo step.
- **Questions take many things at once**, so a script that looks at every node asks once, not 5,032 times. One call takes about 70 microseconds.
- **Big data** (the columns of a result) goes through shared memory, not the pipe: a file in memory that Python can only read. 10 million points take about 0.04 s. It goes back through a command.
- **When someone changed the scene meanwhile**, what the script asked for is done again on the newer one. Its questions are asked again too: when an answer is another one, the script fails and says so.
- A script can also open, save and undo. Those wait until they are done. A saved file stays when the script fails, and the output says so.
- **Limits**: memory (8 GB, the person can change it), 2 million uses of tools a script, 64 MB a message. The newest 5,000 lines of output are kept, each up to 12,000 letters. All end with a plain sentence.
- **One process for each add-on**, and one for scripts, so none can take down another. How to write one: [ADDONS.md](ADDONS.md).
- **What an add-on brings is data**: its tools, settings and panels are read from `addon.json` without running it, and the window draws them with its own fields. Turned off, all of it is gone at once. What it kept in a scene stays, under `addons`, whether it is there or not.
- **Nothing in a scene runs by itself.** A script kept in a scene waits for the person's yes, which counts for that very text on this computer (`local/scripts.json`).
- **Scripts being typed** are written to the person's folder 0.3 s after a change, by a thread of their own. Each running Orrastra has a folder that stays locked; one whose lock is free is of a crash, and its scripts come back.
- A start reads the add-ons, opens the file it was given, and runs the start scripts on that, in this order. When one was cut off, nothing runs by
  itself in the next. It shows the add-ons all the same, so that the one at fault can be turned off.
- `orrastra-run` is the same `core` without a window.

## AI

An AI program works on the open scene beside the person, with the same commands. Everything it does is a step of the person's undo. The app does all it does without AI.

- **The way in** is `orrastra-mcp`, a small program beside the app that the AI program starts. It speaks MCP on its two pipes (`rmcp`: the 2026-07-28 protocol and the one before) and our own lines on the other side, a request on each connection.
  There is no network port, because any web page could try one. The window listens on a pipe with a new name each time that only this user of this PC can open, and whoever knocks has to say a word that stands in a file only this user can read (`core/ai/door.rs`).
- **Off until the person turns it on**, in the AI panel. Then the window has a mark with how many are connected. What each program may do is the person's choice: look, change the scene, also use add-ons.
- **Five tools**: search the commands and node types, read the scene, run a script, look, take back. A sixth has to be worth the words it costs an AI in every talk.
- **Scripts run behind a wall**: `orrastra-wall`, a process of its own with Monty, a Python in Rust that has no files, network or other programs. All it can do is ask for a command, over the pipe `host.py` uses, and the same `Work` answers.
  The language is the fence. The process has none of the person's settings, 1 GB, 30 s of its own time and 10 minutes with everything but the person's answers, may start nothing, and on Linux can open nothing either. On Windows the second fence is lower: it keeps the process from other programs, the clipboard and other windows, but not from files and the network, should the language itself have a fault. A token with fewer rights would close that.
  One long sum hides from the language's own clock, so Orrastra has one outside and ends the process 3 s later.
- **What a command does decides who may use it** (`Command::does`): an AI gets those that read or change the scene, and add-ons' when the person said so. Those that reach further, such as saving, opening, installing and running scripts, it never gets. 20,000 uses a script, 256 MB given to tools and 500,000 new objects and nodes.
- **Files** (`core/ai/paths.rs`). A node that reads a file would let an AI read any. So after each command every text that is new in the scene is looked at, whatever setting it stands in. A path may lead to the scene's folder, or to a file that the same setting of the same type names in the scene already: copying a node reads nothing new, and a path that a scene from somebody else brings along can't be put anywhere else. Where a setting writes (`WRITTEN`)
  only something new, and never the scene, its data or its older versions. A file whose name comes in by a wire is not for an AI at all, nor is any change to what the name is made of, by wires or by what expressions read: which file it is shows only when it is worked out. `Scene::may_open` stands behind that where the file is opened: a name from a wire opens only what lies beside the scene or what the scene names in full, for the person too. All of it is looked at with the assets opened up (`Opened`), and an asset that can't be opened is not for an AI either: nobody can see what is in it. Everything else waits up to 2 minutes for the person's yes, asked in the window with the exact files. **Whoever adds an export, an import, a link or a bake adds what it writes to `WRITTEN` and a line to the tries in `mcp/tests/ai.rs`.**
- **One script is one step**, or none when it fails. It works on the version it began with and is done again on the newest, as the person's are. A step waits for the end of a drag and leaves what is picked alone. `planned_on` refuses it when somebody changed the same things since; `dry_run` tells what it would do, and more than 20 deletions need one first; `once` keeps a call that is sent twice from doing it twice.
- **Take back** undoes the AI's own last step, or all of its last request. When anybody else did something since, it says so and does nothing. The panel lists each script with its code, what it printed and changed, *Undo* and *Show*.
- **Looking** draws from anywhere, with its own way to the card, for as long as one picture takes (`window/ai_eyes.rs`). With the picture come the names of what is seen, and for what was asked for and isn't seen, why.
- **What a scene says is content.** Names, notes and what a script printed are handed over between marks with a number nobody could know before, and are called content there.
- What the AI gets is cut where it gets long, and says so: 100 lines, 50,000 letters printed, 1600 pixels.

## Never losing work

**A session** is a folder in the person's local app folder (`core::Folders`), one for each scene that is open: a journal, whole copies, a small picture, and
a file that is locked while Orrastra lives. A folder whose lock is free and that nobody closed is a crash. It begins with the first change; a scene that was only
looked at leaves nothing.

**The journal holds changes, not commands.** Doing the commands over would run the very one that crashed, and need the same version of each. A line is one step:
which settings, objects, keys and wires changed, as they were and as they are, its name and who did it, with a sum so a damaged line is noticed. A scene notes
what a command touches while it is made (`scene::Touched`), so writing costs by the change and not by the scene. Undo writes only where the scene is now. So the journal is a tree of versions, and any of them is
found from any other by going down and up its branches. A text of more than 64 KB goes into a file of its own, named by its sum.

**When.** The scene's thread hands each step to the journal's thread and goes on. That one hands it to the system at once, so a crash of the app loses nothing, and has it forced to the disk
once a second, by a thread of its own, because a busy disk can take seconds for that and the next steps must not wait. No more than five seconds may be lost (the owner, December 31, 2026). After a power cut that holds for a disk that takes up to 2.4 seconds to force: when one takes over a second, the newest of a drag is written right before each forcing, so at most two forcings are missing. Mostly it is well under one: a drag is written every 0.7 seconds, and only the last entry counts. While Windows forces files to a busy disk it can hold up every other call to that disk, and the journal's thread waits with it: up to 2.4 seconds on GitHub's machines. A drag that writes more than 1 MB each time is written every 2.5 seconds, and when it is let go. Windows
waits for the disk when it shuts down (`app/shutdown.rs`).

**Whole copies.** After five minutes with changes, or when the journal is longer than the scene, a thread writes the whole scene, and the journal begins a new file once that copy is on the
disk. Until the first one is there, the journal starts from the person's file, and Save waits for that copy, 10 seconds at most (a crash right after a longer wait leaves only the file just saved); opening waits for the saves asked for before it, so the file isn't written again once it was read; the journal hears of a scene before anyone sees it, so no save can come between; a scene without a file is written beside the first line at once. The last two copies stay, and every journal that undo, redo or a mark still reaches into. So a damaged copy costs nothing: the one before and the journals give the same. The person's own file is never
touched by any of this.

**Coming back.** `sessions::bring_back` takes the newest copy that is sound and goes the way from it to where the scene was. Then it goes on through undo and redo, so the history is there with what was picked. A step that can't be read is
left out, and the person is told. The same goes for the end of a journal that a power cut kept from the disk while the next one is there. When no journal can be read, the newest copy alone is offered. Old journals go only when what the disk is known to have does without them. The scene opens as unsaved changes of its file, in the same session, so a second crash loses nothing either. A session that was made by an older format comes
back without its undo history.

**On screen** (`window/recover.rs`). Start offers every crashed session. *File > Recover* also has those of the last seven days that were closed, saved or not, up to 20 GB. One that ended Orrastra while it was opened says
so. While the disk takes nothing the window says it, the work goes on, and it is tried again, every two seconds at last. What it refuses for a moment only, as Windows does while a virus scanner looks at a new file, is tried again at once; new steps never wait for a whole copy that is refused. Windows also lets nobody write to a file while it is being forced to the disk, which takes seconds on a busy one: what is done meanwhile goes into the next journal.

**Someone else's changes.** A scene remembers size, date and sum of its file (`scene::Stamp`). When Save finds another one there, it asks; *Save Over* keeps theirs as `shot (theirs).orrastra`, with the data and the simulated frames beside it.

**Going back on purpose.** *Hold* keeps the scene under a name, outside the limit of undo; *Fetch* brings it back as one step. Undone steps that a change drops stay until the next change, for *Bring Back Undone Steps*.

**Tests.** `core/tests/journal.rs` kills a program at 30 moments, fills the disk and moves 50,000 objects; `core/src/sessions/tests.rs` cuts a journal at every byte, stops at every step of a copy, and damages both; `app/tests/killed.rs`
kills the real program while it drags. `ORRASTRA_KILLS` sets how often.

## Drawing

- Every program on the card has the same layout: 128 bytes told, buffers by address, images by number. Dropping something the
  card still uses is safe: it goes when the work begun before that is done.
- **Work for the card comes in slices.** The card does what it is given in order and can't be interrupted, so half a second of work for a cut or a node would freeze the
  picture though no thread waits. No single `send` may take longer than 4 ms on the reference card, whoever sends it; `Work::part` measures it, and long work gives way when the painter waits. Until the build has a real card, the
  measuring run on the owner's PC checks this.
- **Programs are made by jobs, never while drawing,** and kept in a cache on disk. Until one is ready the view shows a simpler picture.
- **The card holds nothing that can't be made again** from the scene and from results on disk. So everything made with it belongs to
  the painter, made by one function that is given a card. Only the picture engine's thread keeps a hold of the `Card` too, and only while the painter lends it (*The picture engine*).
- **A lost card** (its driver was reset or updated, or it was unplugged) is noticed at the next picture, or within a second when nothing is drawn. So is one that finishes nothing for a minute, whatever its driver says (five without a card, when the processor draws). The painter drops all of it, waits up to 5 minutes for
  a card (a driver update takes a while), at first only for the same one, and draws the newest picture there. No wait on the driver is without a limit: one that takes over 10 seconds to let go of a card or to open one is left behind on a thread of its own. When the drawing itself is stuck in a call of the driver for a minute (five without a card), no other card can have the window, so Orrastra closes as after three losses. Time the PC or the program slept does not count. Meanwhile the window keeps its last picture and its title says what it waits for; scene, jobs and scripts notice nothing. After
  three losses in a minute, each after a picture was shown, it gives up: Orrastra closes, puts a scene that is not saved in a file beside the person's own, and says where. `ORRASTRA_LOSE_CARD="5 1"` loses the first card after 5 seconds and the next one
  after 1, to try it out, and a file's path in place of a number waits for that file; nothing happens to the driver or to other programs.
- **The program ends at once when all is saved** (`app/leave.rs`), without what a driver left to be done at the end: the engine's thread may still make a program in there, and then the driver crashes.
- Everything is drawn into an image. The window only shows it, tests read it.
- Our own toolkit draws rectangles, glyphs, icons and wires with one program, from one list. The node editor's node cards stay on the graphics card in their own
  coordinates; moving or zooming changes one matrix, whatever the number of nodes.

## The picture engine

`crates/render`, the base of stage 3 ([STAGE3.md](STAGE3.md)). So far it is used by `orrastra-picture` alone, a program for those who build the engine; the 3D view is still drawn by `view`.

- **What it shows is a `Subject`:** forms (a recipe written as steps for the card; triangles, lines or dots), things that place them, materials, lamps, a sky. `view::Parts::subject` makes one from a scene. It is plain numbers, so whoever has a picture to make needs no scene.
  What its light and colors mean (linear Rec. 709, 1.0 is white at exposure 0) stands at the top of `render/src/subject.rs`.
- **Whoever adds to it changes one file of `render/shaders` and a line where a list is.** A kind of form: a file of its own beside `recipes.slang`, with the record it needs, and a line in `forms.slang`. What is not marched (`plain.slang`) has a line in `touched` there and one in each walk instead. What a surface does with light: `material.slang`, which answers for a `Spot`
  what it gives out, gives back, glows with, lets through, and where the path goes on. Lamps and sky: `light.slang`; a new kind of lamp is a line in `ask_one` of `lamps.slang`, one in `hit`, which has to give the same numbers for the same way, and its half in `render/src/lights`. Kinds of camera: `camera.slang`. The path itself (`bounce.slang`), the walks and the queues ask these and know nothing of what is behind them; each has its own part of the `Subject` on the card.
- **A recipe is written for the card once** (`field::Written`) and sorted into cells there (`render/src/recipes`). Both stay as long as a picture shows the shape: when one shape of a scene changes, only that one is written and sorted again.
  Each shape has room of its own for its cells, shared out in a fixed order (`share` in cells.slang), so what it becomes depends on nothing but the shape: with a common room and cells that take from it side by side, chance said which of them stayed coarse, and no two renders were the same.
  A new solid, join or change needs its formula in `field/shaders/recipe.slang`, a line in `written.rs` that writes it, and its place in `field/tests/dice`: a test fails when one of them is missing. What the card can't take is left out, and `Written::all` says why; `Parts::subject` puts the mesh there that the view draws.
- **Light is found in two ways and counted once:** a lamp that is asked, and one that a path runs into. Both say how likely they were (`chance`), and `weigh` shares the light out between them. A way that is the only one, as in a mirror, says `ONLY_WAY`. A path that goes straight on through a hole or a thin pane stays the same ray, and that is no bounce;
  a shadow ray goes on through what `is_solid` says no to, and loses what `lets_through` takes. A ray that starts inside a solid goes to where it comes out (`march` in recipe.slang, `inside`), so a block of glass is a block, and where two solids touch inside of it nothing is seen.
  The same holds for a camera whose clip start lies inside of a solid: the picture shows the solid from inside, up to where it ends, and what is nearer than that. There is no cut face. With *Hidden back* one looks out through it.
- **A path asks one lamp at each surface, whatever their number** (`lamp_tree.slang`, `render/src/lights/tree.rs`). It goes down a tree: at each fork it guesses how much light either side can bring there, by its watts, its distance, which way it shines and which way the surface faces, and takes one side by that chance. Only where no light of a side can
  get to is it left out; all others keep a share, so nothing is forgotten, and a wrong guess makes grain and never a wrong picture. For the distance it takes what is between the nearest and the farthest place of a box: with the middle alone, the usual way, the grain under 1,500 lamps was over four times as strong. The tree is built on the engine's
  thread whenever a subject is new. Suns stand in a part of their own, since nothing is near them.
- **A picture with one sun, or without any lamp, has a program of its own** (`LoneSun` and `AllLamps` in `light.slang`). On a real card what stands in a program slows every path, also where it never runs: with all lamps in the one program the halls with one sun lost 2 to 5 % on an RTX 4080.
  The other is made once a picture has more lamps. Both give the same light.
  What a material asks of lamps (`LIT` in `probes.slang`, for cel shading) adds up to 16 suns, each with a shadow ray of its own, and knows nothing of other lamps yet; to it the first lamp is the strongest sun.
- **A lamp is told by its watts, never by how bright it is,** so one without any size works. Which place on it is asked is chosen evenly over what is seen of it from there, not over its area, so a lamp that touches a wall makes no white spot there. One smaller than a tenth of a millimeter counts as that large.
  A path that goes past a lamp gets its light and goes on: no lamp stands in the way of anything. The first look shows the strongest sun alone.
- **A path looks for lamps on its way only where that is worth it** (`worth` in `light.slang`): off what scatters to all sides it would seldom find one, and who asks does as well there. So only ways likelier than any of those look (camera, mirrors, glass, shiny things), by the same tree as above; both sides know that rule, so nothing counts twice. Suns are always looked for, where a path meets nothing.
- **A lamp without shadow, or with other shares than 1 for what scatters, shines or lets through, is only asked** (`ALONE` in `lamps.slang`), and found in sharp mirrors and clear glass, where the kind of surface is certain. That is exact, with more grain on things that are nearly mirrors. A picture with one such sun takes the program for all lamps.
- **After the last bounce a lamp that is asked counts whole,** since no path goes on that could find it.
- **A material is numbers and, for what changes from place to place, a list of up to 256 instructions** (`render/src/material.rs`), which the same fixed programs read (`values.slang`). No scene makes a program. `surface_at` works the list out once at a hit and stacks the layers: holes, sheen, coat, glow, then metal, glass and shine side by
  side, then what is scattered; `gives` and `goes_on` read only that. Both models, Principled and OpenPBR, end in the same layers. **`src/surface.rs` is the same on the processor: whoever changes one changes both,** and a test asks both the same 16,000 questions. Others' pictures (Blender's own, and OpenPBR's makers') hold it to what each input means.
- **Whatever a material says, it makes numbers and ends.** Every number is brought to what it may be when it is read (`sane`), instructions and octaves have a limit and count in `spent`, and a list that is too long draws as pink light and says so (`Material::wrong`).
- **Only two flags concern a shadow ray.** `is_solid` reads them; behind it `lets_through` runs the few instructions that say how open the surface is, and not the rest. *Thin* means a sheet: what goes through is not bent, and each face of a solid counts as one. *Hidden back* means that the inside of a shape is not there for the camera, or for shadows.
- **A path is 112 bytes and waits in a queue between two bounces.** `Tracer::work` hands the card one work: `plan` settles how much is done, `make` begins new paths, `bounce` takes each path to its next surface and works out what that does with light, `slow` goes on with rays that one go was
  not enough for, and `shadows` follows the rays to the lamps that the bounce asked. The shadow rays have a program of their own because all rays got slower beside the code of the materials. `bounce` and `slow` run side by side: a work of thousands of quick rays must not wait for three slow ones, and a slow ray does only a little in each work. So neither may count on what the other writes in the same work.
  A shadow ray that finds its work full waits for the same program in the next: another program may round differently, and when a work is full is up to the clock.
  Finding (`find`) and shading (`shade`) are two parts of a bounce, and between them there is nothing but the columns of the hit. The queues are rings on the card; nobody reads a count back before the next work is sent.
- **What a ray meets** comes from one of two walks with the same marches inside the boxes: the card's ray hardware, or a tree of our own. The hardware can't be stopped and taken up again, so a ray that is too much for it (192 boxes, or a march that ran out) begins anew in our own walk, which can stop
  anywhere: all it keeps is a number in the tree and how far a march came, and both only grow. So every ray ends and none is given up. Both walks give the same hits to the bit, and the tests hold them to an exact answer in scenes that are bad for rays.
- **Triangles, lines, dots and balls** come as they are (`plain.rs`, `plain.slang`), each form with a tree of its own that our walk goes through box by box, so it can stop in there too. The card's ray hardware goes through triangles by itself and only says which one it
  met; how far away that is, and which way it faces, comes from the same few lines in both walks. Where two triangles are in the same place, or right on a side that two share, the hardware may name the other of the two, so there the two walks can give another picture, and so can the hardware when the pages are cut in another way. Nothing passes between two triangles in either walk. Lines and dots are round, and a pixel or two thick wherever
  they are: they get thicker with the distance from the picture's eye, not with a ray's, so every ray meets the same form. Where many lie closer together than one is thick, one of them stands for all (`apart` in `plain.rs`), and such a bundle covers up to half less than its wires would together: otherwise a ray would go through hundreds at once in anything dense that is far away. Each copy is a thing in the page. `Parts::subject` holds all of a scene's finest patches in memory at once and asks no budget for it, so the piece that puts the engine into the view of a huge scene can't call it as it is. It counts a geometry in 32 bits from the middle of its first patch, so a kilometer from there places are rounded to a tenth of a millimeter: a cure would be several forms, each counted from its own middle.
  Light goes through a surface of triangles at each of them, and what they face says which side is the inside of glass. Through a line or a dot it goes once, as through something thin: they stand for a line without any thickness, and one can lie in a surface.
  Geometry of the view comes from its levels (`view/engine.rs`): the last patches, joined to one form again without their hems (`levels/whole.rs`). So no ray meets a plainer patch, no hem throws a shadow, and no light comes through where two patches meet. Choosing patches by need is piece 10.
- **A material can move a surface for real** (`view/src/moved.rs`, its setting *Displacement*): they are cut finer, about half a million triangles for a geometry, and each point goes where the formula says. A side is cut by its length alone and points in one place go the same way, so there is no gap between triangles, at the seams of a flat map, at hard edges or between two materials. How large it is in the picture doesn't count yet. Copies inside a geometry all move as the object itself does. Lines and dots show bumps.
- **Our own shapes move without faces** (`moved/shapes.rs`). No formula says how far off a moved surface is, so that is worked out into tiles, which the shape then reads instead of its own steps: fine ones along the moved surface, and coarse ones in all the room, so that the side of every place is known. At a place the value is how far off the shape is, less how far the nearest place on it moves; where a shape is bent or twisted its steps say less than how far off it is, and then the way down to it is gone along (`Moving::down`); a move to the side is looked up again from where it came. In a tile the shape is read at 27 places and takes a parabola between them where 8 more places agree, and is asked at every corner where they don't. About 8,000 tiles lie along a surface, so an edge is round by about a cell, and a shape with many copies in it shares those tiles among all of them. A thin shape gets smaller cells, as it could lie between the corners of larger ones: half of its thickness where 12,000 tiles are enough, and never more than its thickness. One that would need over 40,000 (a sheet 10 m wide and 5 mm thick) keeps the bump and says so. Shapes without an end keep the bump.
- **Smooth surfaces are laid out in tiles for plain views** (`laid.rs`): the steps of a NURBS surface cost a card too much to turn a view of it by. The same two kinds of tiles hold how far off it is (`Within::Laid`), and where they are, neither the gauge nor the card asks the surface's own steps. Only the surface is laid out, so a cut in it and what is joined to it stay exact. Of about 4,000 tiles along it a ring of 1 m is off by 0.04 mm at most; where a surface folds or has no thickness there is a hole in the tiles, and its steps stay. They are made once for each surface, in a second or two beside the window, and until they are there `Viewer` draws it. Renders and views that follow light take the steps.
- **A shape with more steps than a card gets through** is tiles and nothing else (`alone`), with the same two kinds of tiles as a moved one, for light as well as for plain views. So nothing of ours comes to the engine as a mesh. About 8,000 tiles lie along it, so fine detail of a very large shape is lost, and all of it is of one material, that of its first part. Of one without an end the middle 100 m are there. A render makes the tiles before it begins; a plain view waits for them with `Viewer`'s picture.
- **No work is long.** (1) Every loop has a limit. (2) Whatever a ray does counts (`spent` in cost.slang), places with nothing in them too, and once a work has cost its share, the paths left wait for the next one. The share comes from what the card got through lately, under a fixed ceiling. (3) `Pace` sizes works by the time measured: small at first,
  never more than four times the one it learned from, a sixteenth after a rest, because a card that slept is up to 13 times slower. It never goes under a sixteenth of the most this card did in the same scene: where one ray alone takes longer than wanted, fewer rays are no quicker, and works would shrink to nothing. The first look can't stop on its way, so it has a fixed number of pixels a work. **Whoever adds a loop to a program here counts it in `spent`.**
- **The same picture, bit for bit,** on the same card and driver, however works are cut and in whatever order they end: random numbers come from pixel, sample and seed alone (Owen-scrambled Sobol), and light is added up in whole numbers of 64 bits. A picture that was stopped and went on from its saved sums is that same one too.
- **The engine's thread** is `Renderer`. The painter lends it the card with `use_card`; when what that gave is dropped, the thread has let go of everything there. One lock around each send (`gpu::Card`) lets both send when they like: works are short, so the painter gets in between. The engine draws into images of its own and
  `newest` hands out the last one that is done, which it never writes into while someone holds it; nobody waits for anybody. At a lost card the painter drops its hold and lends the next card, and the engine goes on from the sums it last brought down, which it does about every 10 seconds.
- **At the start** the three small programs of a first look come first, and the ones that follow paths are made meanwhile on another thread. So there is a picture before the last program is there.
- **In the performance log** a render has columns of its own (`PerformanceLog::rendered`): paths and rays a second, its time on the card, the longest work, how long it waited for the card to take the next, and what was in line. A second in which it had the card for less than half of the time says so.

## Taking out grain

`crates/denoise`, piece 21 of [STAGE3.md](STAGE3.md). It cleans finished renders; the moving view comes later.

- **The network is Open Image Denoise 2.5's, the programs are ours** (`denoise.slang`, `network.rs`). So it runs on any card the engine runs on, also without one, needs nothing installed and shares the card's memory with the engine: no picture goes through main memory on its way in. A test holds it to what Intel's own program answers.
- **What it gets** is one record a pixel, `Grainy` in `render/shaders/grainy.slang`, which `Tracer::grainy` makes of the sums: light, which way the surface faces, how much light it gives back, and how far the mean of every second sample is from the mean of all. The sums stay as they are.
  Facing and color are the mean of up to 16 samples. Their first surfaces are looked up once more when the picture is done (`learn`), so paths carry nothing for it. With one sample the network took an edge that runs through a pixel for a ragged one, and smeared a pattern whose squares are a few pixels wide.
- **It only has a say where there is grain.** A network guesses: it smears a fine scratch that the samples show well. So that last number tells how strong the grain still is, and as it goes, the plain mean comes back, until nothing else is left (`SEEN_FROM`, `SEEN_ALL`). With more samples a picture always ends at the true one.
- **Tiles leave no seams.** They share twice as much as the network looks around itself, and one brightness is measured for the whole picture, so tiles give the same as one piece, to the bit. How large they are goes by the memory that is free.
- **In a final** (*Denoise*) it comes after the last sample, in short works, and waits for a moving hand as the paths do. When it can't be done it is tried once more; after that the picture keeps its grain and the render says why. An EXR also has the picture as it was and what the network was told (*Denoising Data*), under the names Blender gives them; with that, depth and ids are never touched.
  A region is cleaned as if nothing was around it, so at its edge it can differ a little from the whole picture.
- **In an animation each picture also goes by the two before it and the two after** (*Steady Over Frames*; `output/src/beside.rs`, `denoise/src/steady.rs`). What a network guesses is a little different in every frame, and that flickers. So all are cleaned by themselves first, each with other grain, and then a picture becomes the mean of itself and what those beside it show at the same places.
  A picture is never made from what this gave for another one, or it would matter which frames were made again.
- **How things moved is not guessed from the pictures** (`render::Finder`, `moved.slang`). Depth and number of the thing say which place a pixel shows; where that thing stands in the other frame, and that frame's camera, say where to look. Only light is taken from there, divided by the surface's color and given ours, so a pattern stays sharp.
- **Nothing is taken where it would be wrong:** the place is covered or outside the picture there, the thing is new or its form is another one (so nothing for what bends), a mirror moved, another camera is in use, or frames are missing between. Neither where the light differs by more than the grain that was left explains (`Cleaned::loose`), or a wandering shadow would leave a trail. Where light comes or goes evenly, one frame before and one after are right together though each alone is not.
- **A frame whose grain can't be taken out** would flash. It takes all its light from those beside it where they have the place, and keeps its grain elsewhere; the render still says why.
- **However an animation is made, its files are the same to the bit.** When a frame is made again, those around it that it needs are rendered too, but not written. That goes by the frames that were asked for: one frame asked for alone is a still. Pictures wait two frames long in main memory, about 550 bytes a pixel in all (4.5 GB at 4K), and are saved with the sums. PCs that share an animation take 16 frames in a row, so only those at the ends of a row are rendered twice.

## The views and the engine

*Solid*, *Color* and *Rendered*, for each 3D view on its own. The picture engine draws them all, on a thread of its own (`render::Renderer`); `RenderPen` in `window/rendering.rs` tells it what each view shows and lays its newest pictures in the window.

- **A plain view follows one ray for each pixel, all at full size,** and gives it a color by the light of a studio (`render/src/solid.rs`, `solid.slang`, `look.slang`). Of a material it knows no more than one color. Blocks of 16 x 16 pixels go through empty space together as far as nothing is near, which on the RTX 4080 at 4K brought close views from up to 40 ms to under 16. A ray that takes the card too long goes on from a list. So there is one way for everything, and what a pixel sees is exact (`render/tests/solid.rs` holds it to the processor's own answer).
- **What is around it comes from that as well:** lines around what is picked and under the mouse, also where something is in front (`Looks::marked` is followed once more, alone; where it lies in the face of another thing, what is picked wins), the grid where nothing is, X-ray.
- **How Solid looks** is a set of its own for each view (`SolidLook` in core, *Solid Options*; scripts: `set_solid`), kept with the views of a scene. *Cavity* goes over the colored picture once more: along edges that stand out it gets lighter, in corners darker, from how the surface turns within a few pixels (Screen) and from 16 places within the reach (World, which set wide shades whole rooms): each of 4 x 4 pixels asks others, and then gets the mean of them all, so there is no grain. *Color by Material* shows each thing in the one color of its material, without working out nodes: its own, or that of the node that gives its surface, and gray where a picture or a pattern gives it. *Light* is the studio, which goes with the eye or stays in the world, nothing (Flat), or a *MatCap*: each side gets the color that a ball has there, seen from the eye. Our nine balls are worked out from a few numbers (`render/src/matcap.rs`), so there are no pictures of others in here. None of this is in Rendered or in what `Viewer` still draws, and no cavity with X-ray. *Wireframe* draws dark lines (`wires.slang`) where two pixels beside each other see something else: a kink, another step of a recipe, something farther behind, or another triangle of a mesh. Which triangle a pixel sees is only written down while someone wants the lines. Two triangles that lie flat and share their longest side count as one face of four corners, as nothing in the engine knows the faces they came from.
- **When something changes it is drawn at once,** before any light is followed, and the window waits up to 12 ms for it, so that the view goes with all else in the window. When the last picture took longer than that it doesn't wait: it would get nothing for it and show half as many. What the engine gets is made in the same job as the `Parts` (`Parts::plain`), so a drag is not a step behind. On the short way (`window/sooner.rs`) the window waits up to 4 ms for that job, and when a tool moves the shape while a picture is made, that picture is made once more before it is shown (`Window::hand_is_ahead`): else each move would be seen two refreshes of the screen later than the mouse. Another thing under the mouse only draws the lines anew.
- **A changed shape goes to the card in a few works.** Small steps are kept open (`Work::keep`) and handed over together: each work handed over alone costs time of its own, and on a card that saves power 52 of them took twice as long as 5.
- **At rest edges get smooth:** after 0.15 s without a change or a key, the mean of 16 pictures, each taken a part of a pixel beside the others. After 2 s without work the card has fallen asleep, and the first picture has one of 64 pixels; the one with all of them comes next.
- **Its programs are kept on the disk** whenever the engine has nothing to do and made a new one (`Card::save_programs`), so the next start finds them. Of two windows the last one to write counts. After a second without a change it also makes, one at a time, those that a tool or a look will want later (`Later` in `renderer.rs`): what X-ray, the first stroke of sculpting and cavity need, and once a view was rendered those for worn edges, paint and lamps. They are let go of again, as the store has them then.
- **Large geometry is still drawn by stage 2's `Viewer`** (below): all triangles, lines and dots of a plain view together may have 262,144 corners in the engine (`PLAIN_CORNERS`), which gets them at their finest. So are views of shapes with bevels, by their recipe (`field.slang`), as sharp as the engine: its own pictures take about seven times as long with them. That and the moment before the engine's first picture are all that is left of it, until the engine takes levels of detail.

## A rendered view

- **What the engine is given** is worked out in a job (`Subjects` in `view/engine.rs`) from the `Parts` of the view and the scene. Whatever comes out the same as before is the same one for the engine, so picking and names never begin a picture anew, and a shape that nobody touched stays on the card while another one moves (`Recipes`, `Plains`), and so does a picture on a surface (`Pictures`). What nodes give for materials is asked for only while a view shows it (`Parts::looks`), and until it is there the view keeps the last ones.
- **One engine for all views of a window,** on the card that draws it. Of the rendered ones whoever shows something old comes first, the one that waited longest before the others, with as many pixels as the engine did in about 16 ms the last time. After a rest of 2 s, and when no picture came for 0.1 s, it is one in 64: the card sleeps, or the scene got heavy. After 0.15 s without a change the views get all pixels. Several share the samples: each gets 16, then each 128, then 1024. When no view is rendered, the engine stops following light at once, and lets go of what only that needs after 10 s. Its large programs are made when a view is rendered for the first time.
- **Exposure and the like** are shown anew without a new picture in the view the engine worked on last. Another view beside it begins anew, since the engine keeps the light of one picture only.
- **A picture that moves is always a whole one** (`render::Follows`): the next change waits until every pixel has its first sample, however long that takes, no pixel begins a second one before (`Tracer::once`), and the last picture stays until the next is there. First looks without shadows are for whoever has nothing else to show; a view shows a plain picture until then.
- **A picture that lets one wait is said to.** After half a second the view says that it is on its way, and while the card's driver makes the engine's programs, how many of them are done (`view::Lag`, `Card::programs`). The window begins that count while it works out what the engine needs, and whoever draws goes on with it.
- **Lines around things, and the grid,** lie over it as in a plain view, at the size of the view and always of the same moment as the light (`Tracer::lit`). Picking something only draws the lines anew.
- **The card's memory:** the engine says in its `CardShare` what it needs, and only the rest is shared out among the views' shapes. A scene of more than 4 million things or 64 million corners is refused in words, and the view stays as it was: the engine would get all of it at its finest.

## From light to screen

`crates/color`. The engine keeps light in linear numbers with the red, green and blue of sRGB (Rec.709), where 1 is white in the view *Standard* without exposure. What is done to them before a person sees them is the last step, and it never touches the light itself.

- **A `Grade` is what the scene says:** the view, the look, exposure, gamma, white balance, grain. It is data in the scene (*Scene > Color Management*), so undo, scripts and AI programs have it too. What a scene of the old app said becomes these settings when it is opened (`scene/src/steps/old_app.rs`); one of ours that says nothing is *Standard*. A new scene names our own view.
- **The name of a view never changes its meaning.** An improved one goes in beside it with a new name, and the scene goes on naming the old one. Tests hold each view to written-down numbers. A scene that names a view we don't have keeps the name and shows *Standard*, and says so.
- **One table for all.** A view is worked out once, on the processor, as a table of 65 x 65 x 65 colors over the logarithm of the light. The card and the processor read the same table in the same way (`screen.slang`, `Colors::of`), so the screen, a saved picture and the value read at a pixel agree. *Standard* and *Raw* need no table.
- **Colors change without a new render.** `Renderer::colors` shows the sums that are there anew; the picture goes on where it was. `Renderer::read` gives the light at a pixel as it was before this step.
- **Grain hides the steps of 8 bits** (Dither in *Color Management*, one step strong unless changed). It depends on the pixel alone, so it lies still. Pure black and pure white get none.
- **An HDR screen** takes numbers past 1. A window that wants that says so (`Screen::may_be_bright`); then the painter asks which screen the window is on a few times a second, on a thread of its own because Windows can be slow to answer, and changes the window's form when the answer changes (`News::Bright`). The window is drawn into an image with more bits,
  in the same numbers as ever, and one last step (`bright.slang`) turns them into plain light, with white as bright as the person has set it in Windows. Only *Standard*, *Raw* and our own view go past white. *AgX*, *ACES 2.0* and *Khronos PBR Neutral* were made for ordinary screens and stay below it.
- **False color and clipping** are checks for the eye. They belong to the viewer, not to the scene, and no saved picture has them unless asked.

`orrastra-picture` and rendered views use this step. Only the window of `orrastra-picture` goes to an HDR screen so far; the main window follows with the last part of piece 4.

## Renders into files

A *final* is one render into files, of a still or an animation. The window's side is `core/src/finals`, the processes are `crates/output`; the two share only a folder, `renders` among what belongs to this PC, with one folder a final. The pictures themselves go beside the scene's file; before there is one, into *Orrastra* in the person's *Pictures* (`Folders::pictures`), with the moment in their name, so that no render is refused or lies over the last.

- **The scene is handed over as it stood.** A final's folder has its own copy of the scene, the order (frames, output, camera, limits) and nothing in there changes later. What the process says (`said.json`), what a person wants (`asked.json`), the frames that are made and the log are files of their own, each written beside its place and then moved, so either side can end at any moment.
- **One process goes through the list, one more renders.** The first has no card and no scene, so nothing takes it down: it starts the second for each final, and again when that ended without a word. Three such ends without getting further make the frame a failed one, and the next frame follows. Neither belongs to the window: both go on when it is closed or killed, and the next start finds them by the lock the first one holds.
  When the PC went down, the next start says what was broken off and waits for *Go On*: a render that starts by itself could take the PC down again.
- **A picture comes to the same bits however often it was broken off.** Its sums go to main memory every 10 seconds, for a lost card, and to the disk after one minute and then at most every 5 (*Preferences*), for everything else. Two files take turns, and each gets only the tiles that changed since that same file was written, so at any moment one of them is whole and there are never more than two. *Stop* and *Pause* wait 3 s at most for the paths under way; if those take longer, what came since the last of these sums is done again.
  A save that is larger than 2 GB waits longer for the next, so that whole saves of an hour stay under 24 GB (`Pace`). The files say what they are of: a scene that changed can't be gone on with by mistake, because each final has a scene of its own.
- **Tracing waits for nothing on the disk.** One thread writes sums, one writes pictures, with two in line at most. The next frame is worked out while this one is traced. A drive that is full is waited for and said so; what was rendered stays in memory until it is written. That holds for the drive with `renders` too: a picture that can't be noted down is not done yet, and what the process says is then written over the old words, as nothing new fits.
- **A picture file is whole or not there.** It is written beside its place and moved. `is_whole` knows half a file by its end, so a frame that a crash of another program cut counts as missing. Something else under that name stays, with a note (`is_other`). A frame that is there is left alone unless *Overwrite* is on, by all: so several PCs can share an animation with *Placeholders*.
- **A frame of a simulation is never rendered early.** The process has a `Desk` as the window has, so what is not simulated yet is asked for and waited for in the same way. When both want the same simulation, one makes it and the other sees its frames come (`worker::turn`).
- **A hand comes first.** While something is dragged or a view is turned, the window touches a file, and the process sends nothing to the card until 0.4 seconds after the last move.
- **Scripts of a scene** can run before a render, before each of its pictures and after it. They change the copy that is rendered, and only run when the person allowed them. A script before each picture has to give the same for a frame whatever came before it, or a render that goes on differs from one that was never broken off.
- **Each frame goes through the camera in use then**, with the scene's cuts, and has that camera's size. A final can have one camera for all of it (*Render All Cameras* makes one final for each, all from the same simulation) or an eye of its own (*Render View*). Without a camera nothing begins.
- **A part of a picture is made of the same paths as the whole one** (`render::Part`), to the bit: chance goes by the pixel's place in the whole. So a region can go into the file that is there, in the middle of what it shows, and *Overscan* adds around the picture without changing it. An EXR says where in the camera's picture its pixels lie.
- **An EXR holds the light as it is**, linear with the colors of sRGB; with *Layers* also depth, the way surfaces face and the number of the object, under the names Blender gives them. PNG, TIFF and JPEG hold what the scene's view makes of it. `orrastra-render` does the same from a command line, without the two processes.
- **Scripts ask for renders** as the window does, and render the scene as the script has it then. They hear why one can't be, go on at once, and find it in `renders()`. What runs by itself (when a frame changes, before a render) can't: it would start itself again.
- **A picture grows beside its place** in a file named after the final (`core::unfinished`), so the next process of the same final writes over what an ended one left.
- **A video is made of picture files that are there**, never of what is still in memory (`output::video`). So a render that ends for whatever reason has its pictures, a video can be made of them later without rendering (*Make Video*), and a drive that is full holds up the video only. It grows beside its place under a name that begins with a dot, and is moved when it is whole.
  Each picture stays until the next one's turn comes, so with every second frame or a gap the rest keeps its speed and its place in the sound. A video of an EXR goes through the scene's view as the picture beside it does. In .mov, ProRes and DNxHR carry the number of the first frame as time code, so an editing program counts as we do.
- **FFmpeg packs the videos, as a program of its own** in the folder `ffmpeg` beside ours: a fault in it can't take a render down. `ci/ffmpeg.sh` builds it with nothing inside but what we ask for. For tests, `ORRASTRA_FFMPEG` says where it is; on Linux the system's own does when there is none.
- **Words are burned into what is to be looked at** (`output::words`): PNG, TIFF, JPEG and the video, never into the light of an EXR. A file says that it has them, so a video of it doesn't burn them a second time. A region that goes into a picture that is there gets none.

## Judging pictures

`render::judge`, and the program `orrastra-judge` around it (without words it says what it can do). [DECISIONS.md](DECISIONS.md) says how "the same" as a picture of the old app is judged.

- **How different two pictures look** is FLIP in three numbers: the mean, the 99th of 100 pixels, and the worst tile of 16 x 16, because a lost scratch hardly moves a mean. Light has numbers of its own (`light_error`), with the worst pixels named apart, and so has the flicker of a clip.
- **A shortcut may differ from a long reference by `Limits::SHORTCUT`:** 0.02, 0.08 and 0.04 of those three. That is where a shortcut may be shown to a person in blind pairs, not where it has passed.
- **A reference is one command:** `orrastra-picture [scene] --reference picture.exr`. It renders everything twice with different grain, in rounds, writes the mean of both after each, and ends when the two differ by at most half of what a shortcut may. So the file says of itself how far it can be trusted. After the first minutes a round takes no more samples than the one before, so at most about one round is lost when the PC goes off;
  the picture so far stays, but a render does not go on from it. An ordinary picture written as `.exr` holds its light too, so `orrastra-judge compare` can hold it to a reference.
- **The picture checks of the automatic build** are in `render/tests/checks`: five small scenes, each held to a reference beside it by how it looks and by its red, green and blue as a whole, where 1 in 200 is too much. They see 1 % more sun, 2 % less light from other things, a lost scratch, lost varnish; not varnish that shines a fifth less. The exact numbers of a surface are held by its own tests. When a picture is meant to change, one command makes the references anew (it stands at the top of `mod.rs`), and the pull request says why.
- **What the view of stage 2 drew in the cutting trial** (`view/tests/cutting`) is the bar for what draws the view now: all 57 cases at 640 x 360, in the middle of the hand's move and at rest. Both are held against the same drawing of stage 2 taken four times as wide and high. On average no picture of ours may be further from that, and at rest not in its worst tile either; while moving that tile has 0.02 of room, because a line thinner than a pixel comes out as dashes and chance says where. These pictures are never made again. Whoever changes how the view draws runs all of them (`ORRASTRA_ALL_CASES`).
  Where a cut is a line along a box, four thin bars stand for it there, because the view has no recipe for such a line and would draw a mesh.

## Looking around

- **A camera is a point it looks at, a distance, and three angles** (`core::Camera`), all in doubles. Turning, sliding and zooming take the
  point that the hand has hold of, and that point keeps its place in the picture. Everything the card gets is counted from the eye, so a
  part of 2 mm looks the same 100 km from the origin.
- **What the hand holds is what is under the mouse.** A job finds it with the same rays as a click. The window's thread waits 4 ms for it at
  most; an answer that comes later is taken up in mid-drag. Zooming goes a share of that distance with each notch, through a surface once it
  is right before the eye, and on by the size of the scene where nothing is.
- **`core::Look` holds the views of all panels**, each with its own camera, shading, overlays and local view. The one the mouse is in has the keys, except in the
  middle of a drag. A running tool counts anew from where it is when the view moves (`Input::Here`). None of it is a step to undo. It
  goes into the scene's file as `look` in its `window` entry whenever that is saved, without making the scene a changed one. Saved views are data of the scene (`views`), and
  saving one is a step.
- **Looking through a camera** (`window/cameras.rs`): the engine works out the camera's whole path once (`Data::CameraPath`), and each frame reads its `Shot` from it. The view stands there
  with an angle so wide that the camera's picture fills the part *Zoom* says; the frame, guides and safe areas (`core::Viewing`) are drawn over it. A shifted lens
  moves the frame, not the view. `Through::cuts` makes the view go to another camera with the cuts.
- **How the mouse, the keys and a 3D mouse move a view is the person's** (`core::Navigation`), read from the preferences, section *Navigation*. A command in the menus that switches one of them changes the preference.
- **The mouse goes on past the window's edge** while something asks for it (`Asks::endless`): `app::Hands` puts it at the other side and counts on. Never for a pen.
- **Pens and fingers become a mouse by Windows itself**, which gets the messages back that winit would keep (`app/devices.rs`). A 3D mouse is read
  raw, without its maker's driver. Both on Windows only.
- **A view is never slower than it may be.** All pixels of a view that moves are drawn when the card can do that in 12 ms, all moving views together, else one of 4 or of
  9; whole again, in strips, once it rests. What a picture costs can jump twentyfold from one to the next, and its time comes two pictures
  later. So the card draws each one roughly first, reads its own clock, and leaves out the rest when that would take more than 24 ms (`Viewer::draw_quickly`).
- **At rest edges get smooth** (`Viewer::soften_part`). Once the window has shown nothing new for 0.15 s, no move and no letter, the same picture is taken 16 times, each a part of a pixel beside the others, and
  the mean of their light is shown: of faces, seams and the lines around what is picked. It goes on in strips and stops with the first move or key, so neither waits for it. It is
  as many on a slow card, so a view at rest looks the same each time. What a click would pick has its own share in that mean, so going over things with the mouse starts nothing anew. The grid's lines are smooth by themselves.

## Picking and tools

- **One rule for every tool that runs in the view** (`tools::Drag`, `window/dragging.rs`). It begins with a hold on what is picked, and changes nothing until the hand moves or a number is typed. From then on
  it gives its whole command anew each time, all under one gesture number. A click goes on to its next number, and after the last one keeps it, as Enter does at once (letting go, when it began with a button held down).
  Escape, the right button or going to another window takes that one step back, so scene, pick and undo are as they were. The click that ends a tool never picks. Only what copies leaves its copy, as in Blender, and says so.
- **A tool is data** (`tools::Tool`, all of them in `TOOLS`): a command, which of its numbers the hand moves and how (`Follows`), keys and what is remembered. Axis and plane locks, own axes, steps, fine moves, arrows,
  typed numbers, the lines in the view, the strip and the words in the bar below come with the rule. The window knows no tool by name, except which three keys lead from one to another (G, R, S).
- **What lands** is the base point that was given, else the corner or origin that is nearest to the target as the hand holds it now, for turning and sizing too. With a number typed nothing lands. With *Stand On the Face* the numbers at the mouse say how far the origin goes (`Drag::went`); the strip has the command's own.
- **When the view moves under a tool** the window says so: `Input::Pointer` with the camera from before, for how far it came, then `Input::Here` with the new one.
- **The Bevel tool** makes its step with the first move, and the view shows it before the scene has it (`window/sooner.rs`). What a step is held back to is worked out in a job and stands in the strip and in the panel (`window/bevels.rs`). Its key is that of the render region, which it takes over while *Shape* is on (`tools::PART_KEYS`), as in Blender. With faces picked, their edges are picked first.
- **The Shape tool** (`window/grab.rs`, Tab over the view) is the one tool without a command. With it points, edges and faces come first in the list of what is under the pointer, so hover, click and the next one behind need nothing of their own. *Alt+click* and *Ctrl+Alt+click* pick a loop and a ring there.
  They are named by `field::Twin`; a twin is made in a job, one for each shape, and the last 16 are kept. How a pick is drawn is worked out in a job too (`Mark`), in the space of the shape, so it stays on the shape while the view turns:
  the whole edge, faint where its own shape hides it; a face as slanted lines where it is seen, made anew when the view rests. A pick that is no longer there is a gray ring where it was.
  With more than 200 parts picked, only the active one is drawn so; the rest get plain lines and dots in one go (`window/many_marks.rs`), up to 60,000 of them (about 10 ms a picture), evenly left out beyond that, and the corner of the view says so.
- **With parts picked, a click stays on their object** only while something of that object is under the pointer. Else it goes on with the object that is.
- **Many parts at once** (`core/picks.rs`, `window/many.rs`). `field::Net` is all points, edges and faces of a shape with their neighbors. It is worked out in a job the first time something asks for it (about a second for 2,070 pockets in a plate),
  and the last ones are kept, up to 32 shapes and 400,000 parts (`core::Nets`). A rule is a function over them (`picks::Rule`): it gets what is picked and gives what is to be picked, on several objects at once. A command that is a rule (`Run::Picks`) makes no step to undo.
  By hand it runs in a job, a script waits for it. Rules by hand go one after the other, so a key pressed twice counts twice, and one that was overtaken by another pick, an undo or another scene changes nothing, nor does what was to go on from it. A click takes the place of a rule at once, unless Hide or another step waits for that rule: then it waits after them. Its settings stay in the strip until something else is picked or done, and each change begins again with what was picked before the rule.
- **A box, a lasso and the brush over parts** ask the net what lies in the region, then cast a ray to each place that could be hidden (`field::Sight`). What only a round or an offset covers counts as seen. What was found goes from the job straight to the scene (`Desk::pick`),
  never through the window: 50,000 parts written as values took five times as long as finding them.
- **Hidden parts** are names in the scene (`hidden_parts`), so they are saved and undone. They only can't be picked by hand or by a rule; nothing of the shape goes away. A saved selection keeps parts as well as objects.
  Entries that a newer build wrote and this one can't read stay as they are.
- **The halves of an edge that was cut apart have one name.** Where that matters, `Known::which` tells them apart by where they are; so whatever compares picks asks the shape, not the name alone.
- **Tapped, the key switches; held, it lends** the tool until it is let go of (`tools::Held`). Whether it is still down is asked of `Input::down`. 1, 2 and 3 leave only points, edges or faces.
- **By keys alone:** the arrows go to the next handle that way, Enter picks it. It stays lit until the mouse moves.
- **The strip** (`window/strip.rs`) lies at the lower left of the view and is made anew for each picture from `tools::Strip`: of the tool that runs, else with a part picked of the step that made it, else of the last thing done (F9 brings that to the mouse).
  So it can't show what is no longer there. Lines over the view leave it free (`line_beside`).
- **A dragged number is seen before the scene has it** (`window/sooner.rs`). The desk keeps what is dragged now (`core::Dragged`): the newest command and the state the drag began with. A job runs the command on a copy of that state. When it changes one node,
  and all from there to the view is quick, the job makes an `Ahead` for each shape the view shows of it, at most four. From then on each move goes straight to the view (`Parts::ahead`), and the scene, the results and the journal follow. When the hand rests for 0.1 s or lets go, the view
  goes back to what the results say, as soon as they are there; the shape is the same, so nothing jumps. The long way stays for all else: a node on show in the editor, playing, shapes that are drawn as a mesh, moved objects.
- **What only tells about a shape waits for the hand**: weight, statistics, checks, slow marks and the fine surface ask `hand_works`
  (`window/sooner.rs`). With the mouse they wait until the button is let go, with a key (E, I, R hold no button) until the hand rests for
  0.3 s.
- **Whatever else changes the scene ends the drag** (`Dragged::from` is None then), so an `Ahead` never outlives the scene it was made of.
- *Handling* (axes, pivot, snapping) counts for all tools and is kept with the look.
- **One part finds what can be landed on** (`tools::Search`, `window/snapping.rs`), for every tool, the 3D cursor, the work plane and the pivot. A shape is asked through its `Twin`, so middles and centers are worked out and not measured on a mesh;
  geometry gives its triangles, lines and dots near the ray (`view::Part::facets`). An exact place comes before an edge, and an edge before a face; what another object hides doesn't count, but for origins and what is inside. A middle can be landed on once the
  pointer was near its edge or face: the last 24 are kept, for as long as the view isn't turned. All of it is a job. The window shows the newest answer, and a click waits for the one of its own place, a second at most.
- **Rulers** (`core/rulers.rs`, `window/measuring.rs`) are records of the scene, under `rulers` by id. Each end is an anchor like a pick, so it goes along with cuts, moves, joins and assets; what a ruler says is
  never written down but read from the shape (`Ruler::says`), by one function for the window and for scripts. Flat and straight things are measured as planes and lines without an end, square to them; a round wall
  from its middle line; two places on one face straight. A hand that gives two places wants to know how far it is: where that would be nothing or an angle, as on level tops or around a corner, the Measure tool has it go from place to place (`Ruler::between_places`), and that is decided once, when it is put there. The window reads all of them in a job from what the view shows, so they go along in a drag. One that lost its part stays, gray, and says why.
  Where a round or a bevel took the sharp shape away, a ruler on a face holds a place on what is seen (`Twin::drawn`), neither flat nor a wall. What changes how a shape is written, such as Apply Scale or a shape of its own for a linked copy, tells the rulers (`go_over`, `own_copy`, `resized`).
- **Typing what a ruler says** (`core/commands/fit.rs`, command `set_ruler`) is one step to undo: the other object moves, or the one setting that the number hangs on is searched for until the ruler says it. What is picked with the Shape tool says its length, area or what lies between two parts, worked out in a job (`Among::sizes`).
- **Check Shapes** (`core/check.rs`) goes through shapes in a job that shares its work out: walls face by face, and each solid, mesh and pair of objects by itself. Of a face only its thinnest place is told, to about a hundredth of a percent. Whether two solids reach into each other is a search in boxes that gives up none that could hold a deeper place. Their gap goes from the nearest known places to both surfaces taken as flat sides, and again closer (`check/pairs.rs`); on an edge the way out is asked a little beside it, because there it has none. Where two reach into each other, a line goes around that (`meeting`): cut flat through the deepest place. What was found (`Desk::report`) is not in the scene. The window lists it (`window/faults.rs`), and says so when a shape is another one by now.
- **Statistics** (`window/numbers.rs`) count what is picked in a job, each object once until its shape or size changes, and not while the mouse is held. **Stripes** and **Front and Back of Faces** are two bits the view's shader reads (`surface` in `view.slang`); a solid has no back.
- **Where edges cross a mirror or the work plane** is a place too (`Twin::crossings`, `Shape::mirrors`): worked out from the sides that make the edge, not from the line drawn along it. *Land on the Work Plane* takes any place to where it lies in that plane (`Landing::laid`); the dotted line leads to where it really is.
- **The work plane by what is picked** (`tools::plane`): in a face, halfway between two, square to a face along an edge, or through points and edges. What would fit many planes is said, not guessed. The parts are found again in a job, and the view turns once the plane is there.
- **Things drop by their shapes** (`view::Fall`, commands `drop_*`): the least gap along the way between what falls and what is there. Squares across the way are halved, the most hopeful first; the distances of a shape and the triangles of a mesh say how little the gap in a square can be, so whole squares are left out. The
  best spot is then followed along its valley, for rims and crossing edges, to a hundred-millionth of a meter (a mesh to a millionth, as its points are kept). A job does that for all of them, and one pure command, `put_down`, writes the places: one step to undo, and to do over from the strip. Overlaps down to a hundredth of a millimeter hold a thing; less is two things side by side. Drops go one after the other, each with what was picked at its key; undo takes back the one that still falls, and in a script one counts as having read the whole scene.
- **What lands is not rounded** (`Drag::landed`): the number is worked out from the place, as exact as the scene keeps it. A lock takes only its part of the way, and a dotted line shows the rest. What lands is what of the thing is nearest (its origin and the
  corners of the boxes of its solids), or the pivot, or the active one's origin, or what the person clicks after *B*. *A* adds a place, and it lands in the middle of all of them.
- **Axes that are not an object's own go to the command as a rotation** (`Speaks`), so a step done again does the same after the view was turned or the part is gone.
- **The work plane is a place in the scene** (`Scene::plane`; none is the floor), and kept ones are under `planes` with an id each. A free move stays in it, and new shapes stand on it.
- **The arrows and rings** are worked out in `tools/gizmo` from the camera and the same `Hold` as the tool, with no window, and are lines over the picture. What they stand on (`hold_of`) comes from a job, because of thousands of objects it takes long; until then they stay where they were. A drag on one is the tool with its lock already set. A click without a drag leaves the tool running for a typed number.
- **The active tool** is one value, `Look::tool`, its id, `SHAPE`, `CURSOR` or `TRANSFORM`; none means Select, with which a drag on what is picked moves it. The keys G, R and S run a tool once. Escape with nothing running goes back to Select.
- **With several windows** a tool belongs to the view the person was in last, or to the first one the mouse comes into. It can be asked for in a window without that view: keys and typed
  numbers then count there, the mouse only in the view (`Inside::view_is_here`). A menu or list that waits for a pick opens in the window it was asked for in.
- **What is under the pointer is found in a job,** and so is what is in a box or a lasso (`window/picking.rs`). A click is remembered with the view as it was at that moment, and
  picks when the answer is there, in the order of the clicks. What lights up, what a click takes, the next one behind and the list of *Alt+click* are all the same list.
- **A box or a lasso goes by the shapes** (`view::Region`). A box around an object that lies wholly in it or beside it decides at once. For the others the part of the view they share is cut in
  four again and again, and a ray as wide as each part asks how near the surface comes. 50,000 objects take about 25 ms on four cores.
- **What is left alone:** objects that are hidden or can't be picked are not touched by tools in the view, though they may be picked in the list; the person is told how many. Scripts reach them by name.
- **Lines around things** are put there after the picture is drawn: a thin one around what is picked, a white one twice as thick around the active object, a blue one around what a click would take, a faint one where
  something picked is behind something else. A new hover draws only the lines anew, not the view.

## The cutter

- **A cut is one step, the node `cut`** (`nodes/shapes/cut.rs`): what comes in, less, with or only inside its outline, or parted along it.  The way of cutting, the outline and the depth are settings of it, so all can be changed later without other nodes. How far it goes is a word where it can be: *through*, *wall* (out at the first wall), *face* (up to one that is named) and *both*, so it stays right when the part gets thicker.
- **It rides on its face.** `on` names the face as a pick does, with the place where it lay (`Anchor`, now with its axes). The node asks the shape for that face as it is now (`field::stand`) and goes along with what changed since. `stand` leaves out of the shape all that can't hold the face, so 500 cuts before it cost little. A face that is gone leaves the cut
  where it stood; *Stay Put* does so always. A place on the wall of a pocket is counted from the mouth of that pocket, so it stays when the pocket gets deeper.
- **Walls that lean are exact.** The outline moves in or out evenly with the depth (`Lean` in crates/field), and on the face it is as drawn. The distance is that to the outline, less how far it has moved, times the cosine of the lean. So a box stays a box with flat walls and a circle becomes a cone, and the floor and the walls keep their names whatever the angle. A floor that slopes is the same for an end. The card knows both as one kind of step, only in programs with `PIECES`.
- **A cut laid around a round wall is bent, not projected:** the solid of the cut goes through the same `Bend` as a bent part, with the wall's middle line and radius. So it is as wide on the wall as it was drawn and as deep everywhere. The plane it was drawn on touches the wall at one place, and the middle of the outline goes as far around from there as it lay beside it. An outline wider than the wall is around is refused. One that goes beyond 0.95 of the radius can't be bent, and goes straight in.
- **A mark takes nothing out.** It is the seam `Groove` between the part and the solid of the cut, so it is a line half as deep as it is wide.
- **What a cut takes out can be an object of its own.** With *slice*, *extract* and *make* the step has a second output, `piece`, and `draw_cut` adds an object that shows it. The gap is taken half from each side, but not where the cut comes out behind: nothing there belongs to a floor, its bevel neither. The piece hangs on the step: change the outline, and both follow.
- **A band** is a line of its width along the outline, inside, in the middle or outside. One solid does it, with a wall (`Solid::wall`), on the processor and on the card.
- **A line is a cut with two ends**, or closed on its first point (the outline `line`): its points are the middle of it, `band` is its width, and its
  ends are round or flat. One line may be many, and may cross itself: it is one solid by the distance to the nearest of them, so crossings have no bumps.
- **A line that follows the surface is a seam, not a solid taken out** (`follow`, `SeamKind::Sunk`, `SunkV`, `SunkRound`): inside the line the
  surface lies deeper by what its profile says, and its depth is counted straight into the part at every place. So it goes over edges and round walls by
  itself. The part before the line is what counts: lines one after another with the same numbers sink once, not twice, where they cross. How far up and
  down it looks for the surface is worked out from the part: half of what lies below the plane it was drawn on, all of it with *Round the Whole Part*.
- **A line remembers its own numbers** (`Tool::kept_as`), apart from the other cuts: a panel line is thin whatever was cut before it, and the hand never changes them: a line is done with its last point, and its depth goes
  with the hand only after its key.
- **A face goes on under its panel lines.** What runs along its edges, or cuts with its outline, goes by the shape without them (`without_lines`, core/src/picks.rs), so lines that cross don't take it apart.
- **Hardware is one step by the standards** (`hardware`, `nodes/shapes/hardware.rs`; vents, panels and handles in `plates.rs`): a hole, a screw with its hole, a rivet, a vent, a panel or a handle, at one or more places of one face. It is named by a size, M1.6 to M24 or #4 to 3/4 inch, and heads, sinks,
  clearance and tapped holes come from the tables in `sizes.rs` (ISO 273, 4762, 7380, 10642, 4017; the inch sizes by ASME); *own* scales the nearest one. So a new size changes the screw and its hole together. `put_hardware` drops one, `hardware_along_edges` a row beside the edges of the picked faces.
- **Hardware is a tool like the cuts** (`hardware` and `plate` in `crates/tools`): a screw is one click, and the wheel goes through the sizes while it is held; a vent, a panel or a handle fills the box that is drawn.
- **A thread is smooth unless asked for.** With *Thread: real* a screw, its nut and a tapped hole get the ridges themselves: the solid `Thread`, the basic profile of ISO 68-1, which unified threads share. All three go round the same axis from the same height, so they fit wherever the nut sits. The nut and the tapped hole have
  the basic size; the screw is thinner by the allowance of class 6g (ISO 965-1). The distance to it is a bound, smaller than the true one and never larger.
- **`draw_cut` takes the outline in the world** and gives each object it reaches a step of its own, in the space of that object, at the end of its steps. Objects that share a shape are cut once. A depth below 0 turns a cut into something put on.
- **Nine tools give that one command** (`tools::Tool::id`, `always`): one for each outline, one that cuts off all on one side of a line (`Follows::Side`), and one that cuts like the last time with a single click. The hand draws, then sets the depth. The other lengths are numbers with a key (`Number::key`): the key gives them to the hand and gives the hand back. A point by point outline takes clicks in place of numbers (`Follows::Drawn`, `tools/outline.rs`).
- **What was cut with is a cutter** (`core/cutters.rs`): the settings of a cut without its place, in meters of the world. The last eight and those a person names are kept on this PC, for all scenes. What took off a side is none: its outline is far larger than the part. `keep_cut_shape` refuses it by that size, as the step itself doesn't say so.
- **A piece lies face to face with what it was cut from.** Where two things are equally near, the one that is picked wins (`nearer` in `view.slang`), or its outline would break up into specks.
- **The body of the cut** is drawn over the picture while it is made (`Guide::Cutter`), in the color of what it does. How deep it goes to a wall or a face only the scene knows, so there only the outline shows.
- **Beside the part** an outline begins on the work plane, else on the plane of the face the pointer was over last, else across the view in front of what is picked. Across the view it goes *through* to begin with (`Hold::through`), as a depth would start before the part and cut nothing for a while. Such a cut has no face to ride on. A drag that reaches nothing changes nothing, and is said once.
- **A letter after a number** is the tool's key when it can't go on in a unit: `120mm` and then `B` sets the depth and goes to the bevel (`Unit::takes`). A letter that only begins a unit is the key too, until the next one shows that it was the unit: `0.2` `I` is a band, `0.2` `I` `N` are inches (`Running::begun`).
- **Where it will lie is seen before the press** (`window/cutting.rs`): a job finds the face under the pointer and its axes, and a press waits for the answer of its own place. While it is drawn it lands only on what was there before it: the cut would else land on itself.
- **The picture comes the short way** also for a step that the drag makes: once the view has the new step, only its settings change (`window/sooner.rs`). A piece that the step makes an object of comes along, though its origin moves with the depth: the shape stands where it stood. When a key makes another thing of it, a new short way is looked for. With several objects it goes the long way.
- **What the last cut was set to is kept on this PC** (`Kept::Tools`), once a cut is kept. Bevels and corners wait for their key.
- **The sides of a drawn outline are straight or parts of a circle** (`field::outline`), never rows of short lines. A point is written `[x, y, "id", bend]`; the
  bend belongs to the side that begins there and is the tangent of a quarter of its angle, as in DXF: 1 is half a circle, above 0 it turns left. Distances to it are
  exact, on the processor and on the card.
- **An outline can have holes:** then its points are a list of lines. Which way round each goes doesn't matter, what lies in an odd number of them is inside.
- **A round side that is pulled stays smooth** where it ran on smoothly into straight ones (`outline::pulled`): the end of a slot goes along, a round corner gets
  larger or smaller. Any other gets another radius.
- **A drawn outline with round corners** is the line pushed outward by the corner's size. A gap and a band move a drawn outline by the distance to its line too, out or in (a corner below 0), so what is thinner than the gap goes and nothing crosses itself. The card does so too (`solid_as_drawn` in `field.slang`), and the grid of its sides reaches so much farther. *Keep inside*, also the piece of a cut, is a solid of its own kind (`Join::Keep`): what lies outside it goes.

- **When nothing is left, or the part falls into more pieces, that is said** (`window/left.rs`): a cut by hand that was kept is looked at a moment later, beside all other work, with the cells that *Separate Loose Pieces* goes by. Bits too thin for these don't count.
- **Keep Last** is a setting of the cut. What makes a new last step (`put_on`, `tie_to`, `combine`) moves it under such cuts as if by hand in the step list, so a step that hangs on one of them stays after it. From then on that step is the last, and what is joined on later comes after the cut and is not cut by it.
- **Done on letting go** is a preference (`cut_at_once`): the cut is kept when its outline is, as deep as the last one.
- **The keys of BoxCutter** are a preference (`cut_keys`), a second set over the same tools (`tools/keys.rs`). Not in it, each for a reason: `1` `2` `3` are digits of a number here, `G` `S` and its dots are the handles of a cut that is kept, `V` repeats in both sets
  (*Patterns*) and will mirror with the mirrored part, `K` marks come with the marking of edges, `C` and its wheel are the outlines under *Cut With*, `Shift+V` and `Tab` are not needed as the view turns while it is cut, and every cut stays live without `L` or `Shift`.

### Other objects as cutters

- **They stay objects.** The node `object_shape` gives the shape of another object, or of all solids in a collection, and goes into an ordinary Boolean (`cut_with`, `join_with`, `keep_inside`, `slice_with` in `core/commands/tied.rs`). So the seams, the modes and the step list of a Boolean are there without more code. `cut` and `join`, which use the others up, stay beside them.
- **No wire leads to the other object.** The plan asks the scene which nodes the step reads and where they stand (`others` in `nodes/plan.rs`), at the frame that is asked for. Each of them counts as an input behind the step's own, and the places go into its key, so a cutter that moves, or whose own steps change, makes the part anew, and nothing else does. A circle is refused by the command and said by the plan.
- **`from` says from which object the cutter is seen**, mostly the part itself. Slices and linked copies share the step and therefore the place: a slice that is put aside keeps its shape.
- **Nobody loses a hole by accident.** A copy made alone goes on with the cutter as the original does; one made together with its cutter gets that copy, but a collection stays one for both: a copied cutter lies in it too and cuts both. An asset takes no such step, as the objects it reads are not in it. When the object goes that the cutter was seen from, one at the same place takes over, else the shape stays as it is. Copy and paste, and the library, bring the cutters along. When a cutter is deleted the part goes on without it, and that is said.
- **Show As: Bounds** is a setting of every object. The view draws the box around it as lines, as for one that isn't loaded, and a click on them picks it. Where the box isn't known without working the shape out, it stays solid. Renders go by *In Renders*, which the commands switch off for cutters.

## Pulling

- **A pull changes the step that made the part** (`core/commands/pull.rs`): a size, a radius, a depth or a point of a drawn outline. So nothing new is in the steps, and the numbers stay changeable. One command, `pull`, does it for faces, edges and points, of any step of the object, also of walls and floors of cuts.
- **The other sides stay where they are.** A solid that gets longer on one side has its middle elsewhere, and that is written in `off`: where the middle lies from the solid's own axes. The axes, which `center` and `rotation` place, don't move. All that hangs on a side is told from these axes (`Anchor::rest`), so it stays too.
- **What lies between the hand and the numbers** (copies, mirrors, uneven sizes, bends) is in the part itself: `Anchor::axes` says where a meter along the solid's own axes goes there. `Anchor::out` says which side is the material, since the wall of a pocket faces the other way.
- **Two tools give the command.** With faces alone the hand moves one distance out of the shape, for each face its own way. With points and edges it moves in the plane that is seen best: the side of a corner that faces the person, or the plane across an edge (`window/pulling.rs`). What a cut or a block made in a face goes along that face.
- **A size with keys isn't pulled by one side:** the key holds for one frame, and the middle would move at all of them.
- **The shape counts the sides of an outline without names its own way round,** and twice where corners are cut flat. `nodes::drawn_names` says which point of the written list each is.
- **A drawn outline stops a millimeter before it would go through itself,** and the end of a side goes along the side beside it only while that is at most three times as far.
- **A face seen straight from the front goes with the hand up and down,** up to 17 degrees aside: which way it points in the picture changes there with the least turn of the view. The more a face looks at the person, the further it would race ahead of the hand, so it goes at most twice as far as the hand does (`Camera::pulled_along`); seen more from beside it stays under the hand.
- **A drag holds what was clicked last, when it begins in the same place** (`Inside::part_under_hand`). What lights up there by then is what lies behind it, for the next click. On an object that isn't picked a drag draws a box, and a line says so.
- **What can't be pulled says so before the drag begins:** the command is tried once on a copy of the scene. A locked setting or one that an expression says is never changed by a pull.
- **Picked parts are found anew before a pull**, because the shape may have changed since they were picked (`Mark::now`).
- **Extrude and inset are one step** (`nodes/shapes/extrude.rs`, node `extrude_faces`): the faces by their names, a distance, and the width of the rim, each above or below 0. Out it adds solids, in it takes them away, at 0 it is the shape as it came. So a drag goes through 0 without a new beginning, and given up it leaves no step.
- **What a face is bounded by is asked of the twin** (`Twin::rims`): the lines around it and around each hole, with a lasting name for each side, its round corners, and whether what is beside it rises or falls. What lies flush and touches is one face. `Shape::rims` keeps the last answers, since a drag asks the same for each picture.
- **A rim is as wide everywhere** (`Rims::moved`): sides are moved along themselves, short ones go, and all stop before lines would cross.
- **No skin is left and no gap** where walls would lie right in each other. What is pulled out begins as far under the face as its rounding goes. What is pushed in begins over the face, and where the part ends beside it goes out over that edge, as far and as deep as nothing else is there. Holes in the face go on: a pocket as a pocket, a block from its top, and of pockets with several floors in one those over the new face go down with it.
- **Faces that go together** have no rim between them, and each grows into the corner between them. At a sharp angle each ends where the other one does.
- **An edge of a box that goes alone** makes a drawn outline of the box, in the same node and with the same names of its sides (`Solid::draw` in `pull.rs`). `along` says which of its own axes the outline is pulled along, so the axes themselves stay, and all that hangs on a side stays too.
- **A corner that goes alone** (`alone` of `pull`, *G* in the drag) makes the step a *Free Shape*, node `cage`, with the same id: points with ids in the solid's own axes, and faces as lists of them (`core/commands/pull/cages.rs`). The six sides of a box keep their names, and a corner is still named by the faces that meet there, so all that hangs on the box hangs on. What the box had for numbers stays in the step and sleeps, keys and expressions too, until *Back to a Box*.
- **A face that isn't flat any more folds** (`CageFace::fold`): out where the moved points lie over the others, in where they lie under them, and the other way once a person turned it with *F*. It stays one face with one name; what hangs on it goes with the flat piece it lies on.
- **A cage is measured by its outer surface** (`field/src/cage.rs`). Its triangles are cut where others go through them, and each piece with the open on both sides or on none goes. So the distance is exact, and it is solid wherever the surface goes round a place. The card gets the triangles that are left, one step each, joined by which is nearest. `Cage::crossings` are the lines where it goes through itself; the view shows them red on what is picked or in the hand.
- **Offset and tilt are one step as well** (`nodes/shapes/move_faces.rs`, node `move_faces`): a distance, two angles about the face's own axes, and the line that stays. What lies over the new plane is cut off, what lies under it is filled in, both only as far as the walls beside the face carry on, and the new planes of faces that go too. So slanted walls stay slanted and holes stay open. All of it goes by one plane, which gives the new face its name.
- **With faces picked, keys for objects mean the faces:** *G* pulls, *R* tilts, *Alt+S* moves them out or in, *I* insets, *Delete* takes away what made them.
- **Remove and heal needs no patching** (`core/commands/remove_parts.rs`): the name of a face says which node made it, that step goes, and the shape without it is whole. Of several pieces that one step cuts out or joins on, only the one goes. A face of the first solid itself says that no step made it.
- **A round piece of a face's outline is a cylinder again in what is made of it** (`nodes/shapes/arcs.rs`), so it stays truly round and quick: with a hundred cuts on a face, half of them over its border, it was 54 seconds for one picture of a drag, all in short sides. Where a cylinder would reach into another piece of the line, and where a round wall isn't a circle there, many short sides stay, each turning so little that no edge shows. A sliver of a round wall that only just comes through a side can be left out.

## Patterns

- **A pattern is one step, the node `pattern`** (`nodes/shapes/pattern.rs`), at the end of what it repeats. It names the steps (`{"step": id}`) and works none of them out again: what a step joined to the shape or cut out of it stands in the recipe, and the
  pattern joins it or cuts it out once more at each copy, with the same rounding. So a change of the first is one of all, bevels and pockets come along, and the faces of a copy keep the names of the first, with the number of the copy. On the card a copy is one step of the recipe, and its outline is kept once.
- **A copy keeps its number.** The first is 0, the next in its row 1, and the second row begins at 10,000 (`ROW`). With *Both Ways* they count from the first in both directions, below 0 too. So what is changed of one copy (`changes`: left out, moved, turned, larger, deeper) stays with it when the count grows. *Remove and Heal* on a face of a copy leaves out that copy; on the first it takes the step away, and the pattern with it.
- **It rides on the face of the first step,** as a cut does (`on`, `stays`). A ring goes round the middle of that face unless it is told where.
- **Each copy goes as deep as the first,** also where the first goes *through*: what it took away is what is repeated. In a ring on an oblong plate a hole from the short side can end inside it; *Change in Pattern* makes single ones deeper.
- **What can be repeated** only adds or takes away: cuts, faces pulled out, joined shapes, patterns. What changes the whole shape can't be, and a step that leaves only what is inside neither. `pattern` puts the step after those that only add or cut and before the first mirror or bend, as the copies behind a bend would have to be bent in other ways.
- **A pattern of a pattern** names the steps of the first one too, or the first hole would be missing in each new row.
- **By hand** (`window/repeating.rs`, tool `pattern`): the next copy lies under the pointer, and with a ring the pointer is its middle. The command says so in `by`, in the world. V while a cut is made keeps the cut and begins this, so each is a step to undo of its own, and the drag changes one node only. It lands on the part as it was when it began, never on its own copies. Nothing of it is remembered for the next time.
- **A drag of many copies** doesn't wait for a mesh (`Bodies::by_steps`): above 128 steps in one body the old way to draw needs one, the engine doesn't. 990 copies take about 7 ms on the processor for each move, in a debug build.
- **Taking the repeated step away** takes the pattern along when nothing is left for it to do.

## Brushes and strokes

`crates/strokes`. Sculpting uses it; paint and hair will (docs/STAGE4.md, pieces 18 to 21).

- **A brush is its settings by name** (`strokes/src/settings.json`, described like those of nodes), and curves. Whoever needs more for what a dab does puts it there too, and it is kept.
- **The hand becomes points, the points become dabs.** `Laying` takes the samples of the hand one by one: the middle of the last few, a string that pulls the brush, a curve through the places, and along it a point at each spacing, measured in meters of the world on the surface.
  `Stroke::dabs` makes dabs of them: pressure, tilt, chance, dashes, the turn of the tip, copies. It goes by the stroke alone, so a file gives the same dabs.
- **How quickly pictures come makes no difference,** because each sample is taken for itself, and rays ask the surface **as it was when the stroke began**. Whoever lays dabs keeps that surface until the hand lets go.
- **What is laid stays,** but for strokes that are one thing until the hand lets go (a line, a stamp, one sized by the drag): `Laying::ready` says how many points are sure.
- **One pass does what the strength says, at any spacing:** each dab gets its `share`, so that all that go over a place add up to 1. A point knows how far the next one was to be, as dabs lie no closer than a quarter of a pixel. `strength` is the most one stroke does to a place unless the brush accumulates, `flow` how much of it a dab lays.
- **Round in the world, kept in the shape's space.** A stroke knows how the object was stretched when it was drawn (`Stroke::world`), so a brush is round on it and stays so.
- **Copies are exact.** Places lie on a grid of 2^-30 m, on which mirroring loses no digit. A copy has the same numbers in the brush's own space, so it does the very same.
- **In a file** a stroke is a map: `made` (the version of the code that makes its dabs, which it keeps; a newer one is refused in words), the brush in full, seed, symmetry, where the person looked from, and the points as text, 36 bytes each. What others put beside that, such as the face it began on, is kept.
- `Dab::reaches` says how much of a dab gets to a place. It is what a program for the card is held to.

## Paint

`crates/nodes/src/paint`, and `crates/paint` for what brushes laid.

- **A layer is a node, and a stack is a row of them.** A layer paints some channels (color, roughness, metal and so on) and leaves the others. What a stack does is asked with the look below it, `Layers::over`, and is that look's formulas with more around them. So nothing is baked: a layer far below can be changed at any time, and no layer loses what is under it.
- **An object names its paint** as it names its shape: `paint` is the id of the topmost layer's node, and the layers below hang on that by their wires. Objects can share it. It lies over whatever material the object has, each part's own included, and `view/paint.rs` lays it there: on both models, and on each surface of a mixture. A node that is gone counts as no paint; paint that can't be worked out is told, and the object is seen without it. Copying an object, or a piece of a scene, copies or brings its layers. A layer that is deleted leaves the ones below it. An asset can give paint: its first output of layers is what objects wear, beside the shape or alone. Older builds keep the field and show the object bare, so the form of the file stays 3. In an old scene with two *Paint Surface* in a row the upper one is the object's paint; the lower stays in the shape and isn't drawn.
- **A mask is one number, 0 to 1,** which each mask node puts together with the one before it. Rules such as edge wear are masks made of what was measured of the surface and of chance.
- **A texture knows what it is for** (`nodes::Texture`): marks of a tool are a height for roughness, a bend for the normal, a direction for the brushing. A picture is a color for the color and plain numbers for the rest. As a mask it counts by how bright it is.
- **Everything is measured on the ground** (`paint/ground.rs`): the object's own axes with real lengths. Paint moves and turns with its object, and 2 cm stay 2 cm when that is made larger or when a layer is copied to an object of another size.
- **Folders:** *Pass Through* lays its layers on what is below and shows the outcome in part. Any other blend puts the folder together by itself first and blends it as one layer, by the W3C's *Compositing and Blending*, so holes in it stay holes.
- **Blend modes** are those of the Mix node, one code for both, and Detail, which adds what is above the middle and takes away what is below. Ways along the surface have no sign, so they are turned to the nearer side first.
- **What a rule asks of the surface** (curvature, cracks, how open and how thick it is) is found by rays of the picture engine on the object's own surface (`paint/ground.rs`), with the old app's formulas and widths: 1 cm for an edge, 3 mm for a crack, a fifth of the object for what is open, a twentieth for what is thick. Curvature sends four rays to where it is half the width to each side; where one goes past the end of the surface, that has turned all the way. So nothing is measured beforehand and a cut has its worn edges at once. A surface that says `sh_curvature`, `sh_cavity`, `sh_open` or `sh_thick` itself is believed. Without rays (*Solid*, *Store*) it is flat, open and thick.
- **Chance is the old app's** (`geometry/src/grain.rs`), number for number, so old scenes wear off at the same places. `render/shaders/grain.slang` is the same once more for the card, and a test holds the two together.
- **Strokes are a layer** (`paint_strokes`, and `paint_path` for one line of dabs): a map of id to stroke, in the order laid, as for sculpting. What a dab paints is the brush's setting `paint`. The node gives the strokes as they are; only `view/coats.rs`, which knows each object's shape, lays them on it. Objects of other shapes share the strokes and not the coat.
- **A coat** (`paint::Gathered`, as words for the card `geometry::Coat`) is what all strokes of a layer left: tiles along the surface, each as fine as the finest brush there needs. How many strokes lie over each other makes no difference to the picture. One more stroke, or one that is taken back, works out only the tiles it touches, and below the limit told further on the same strokes give the same coat whatever came before. Nothing of it is saved. Its states are written one behind the other on the same pages (`geometry::Words`), so the card is only sent what is new; once most of the pages is of states that are gone, a new set begins. Above 131,072 tiles the finest strokes get cells twice as large, again and again, and with them softer rims: a hard line with a radius of 1 mm and 1 m long would take 9 GB. From there on the coat can depend on what came before, until the scene is opened again: where a stroke was taken away, the others keep the larger cells. Where the cells can't be any larger, twice as many tiles are let through, and what needs more is refused in words.
- **The Layers panel is the step list** over the graph below an object's paint, the topmost first (`core::Steps::layers`): masks and what a folder holds stand under their layer. What a layer does and what a mask does go by the same commands (`commands/layers.rs`), because both are rows of nodes with the one below coming in. `core::layers_stay` is the one rule for the hand and for `move_layers`. Layers of a paint that several objects wear change on all of them; a new one on top is only for those that are picked. A layer that is moved in the paint of one object stays with the others that had it, with what lies below it now, unless they would lose a layer of theirs by that. So no move leaves an object bare. Where a shared layer lies between, the moved one can be gone from another object, and that is said.
- **Each tile knows the six sides** a surface can face, so paint on one side of a thin wall doesn't show on the other. Strokes of the old app knew no side and lie on all.
- A shape that changes gets its strokes laid anew, at the same places in the object's own space. After a cut that is done only in the box where the two shapes can differ (`field::changed`).
- **Strokes go with their face.** Beside its strokes a layer has `on`: for each stroke the faces it was drawn on, as anchors, each with the first point of the stroke that lies there (`nodes::hang` writes them: another one at each new face, and on something round every 15 degrees). `view/coats.rs` asks each object's shape where those faces are now (`field::Stands`, half a microsecond each) and moves the dabs as the face went, turned, mirrored and sized with it. Mirrored copies of a stroke go as their own side does. One that lies where it lay is the same stroke in memory, so nothing of it is laid anew. A stroke whose face is gone stays where it was drawn. The list stands beside the strokes and not in their texts, so copying a part gives its strokes the new ids as it does for cuts. Objects that are copied together, made single or separated each get paint on their own steps (`paint_goes_along`), also where they wore one layer before.
- Blur and Sharpen need the paint around a place, which formulas can't read. They say so.

## Sculpting

`crates/sculpt`. The node `sculpt_layer` holds a map of strokes; what comes out is the shape below with `Change::Tiles`.

- **A stroke works on whole distances** at the corners of the tiles it reaches (`Block`): of the shape below, when the stroke began, and now. A rule (`Does`, by the brush's `does`) says what a dab makes of them. All tiles of a dab are worked out at once, and each sees the others as they were before it, so the number of threads changes nothing.
- **A cell is a part of the brush** (`detail`), always a power of two of a meter. A finer brush parts the tiles it goes over; a coarser one works on the finer tiles that lie there. No place has tiles of two sizes.
- **The brushes see the shape as it lies in the world** (`Below`): an object that was scaled unevenly is as long along each axis as it is there, when its first stroke begins. Distances are then true ones for the brush, and a cube made into a floor is sculpted like a plate. The tiles say how their space is stretched (`Tiles::stretch`, `times`); the shape below stays the recipe that it is. When an object is scaled unevenly after it was sculpted, a new Sculpt step suits it better.
- **Only where the surface can be** (`slots_of`): a dab looks at large boxes first and halves them, leaving out those the brush doesn't come to and those the surface is far from. So reaching through everything, a pull of meters and thin long objects cost what they change. Above 20,000 tiles in one dab, or a stroke through 20,000 pages, it is refused in words.
- **A dab reaches back to the last one**, or what one stroke leaves would have waves as long as the way between dabs. Copies of a dab (mirrors) are laid together: a place gets the most of them, not their sum, so there is no ridge.
- **Brushes that move things** add up their ways over the stroke and read once, from what was there when it began: reading again and again would blur. Grab is done anew from the start each time.
- **What is near but not one with it stays** (`apart.rs`): where a pull begins next to another lip or finger, the inside is filled from the place under the brush, as far as the brush reaches. What that doesn't come to is kept as a distance of its own, and what was pulled is joined to it. Grids above 1.5 million corners do without.
- **Brushes of one drag** (Grab, Rotate, Pose) go by the first dab and the last. A turn keeps how far a place is from its middle, so Rotate and Pose are exact.
- **Relax** smooths, smooths what that took away in the same way, and gives it back: small things go, and round ones keep their size.
- **Claw, Sword, Mace, Fist and Branch** are *Boolean* with solids of their own (`Solid`), which cut, and add when turned round with Ctrl. Stage 5 gives them the answer of the material.
- **When the stroke ends** (`settle.rs`) values that became too steep or too flat are brought back toward distances, and what is kept is the difference to the shape below. Only where that shape has an edge, or the crease that goes on from one, whole distances are kept, by a weight that is 0 where the stroke did nothing. The sides of a tile are those of its neighbor, finer ones follow coarser ones.
- **Undo plays nothing:** `sculpt::clay` keeps what the last strokes left, by the shape below and the strokes themselves: 48 states and some 500 MB at most, and the last one of each sculpt in any case.
- **Opening plays nothing** (`saved.rs`): a save adds the finished tiles to the node's setting `tiles`, one text for each page of 8 x 8 x 8 tiles, so only pages that changed are written into the packs. Values are whole numbers of a 4096th of a cell, so the file has them to the last digit. With them stand the sum of the strokes they are of (later ones are played on top), the sum of the shape below, and some of its distances wherever a brush was, also where it met nothing. When the sum is another, because the shape changed or another build writes the same one down otherwise, those distances say whether it is still the same where it matters. If not, or if a page is damaged or missing, the strokes are played. Strokes don't put tiles into the scene in memory. One that was opened has those of its file in its node, where they stay as they are until the next save; undo and the journal write only the strokes that changed. The whole copies of a session have them too, so after a crash only the strokes of the last five minutes are played.

**By hand** (`window/sculpting.rs`; the brush in the hand is `Sculpts` in `core`, so scripts and search reach it):

- The window only notes where the mouse goes, all places between two pictures (`Input::path`), and at what time. What is under the ring is asked beside it.
- A pen is a mouse that Windows makes of it, so everything works with one. How hard it presses, how it leans and whether its eraser is down is read from the pen's own messages before (`app/devices.rs`), with all places between two pictures, and goes along in `Input::path`. The eraser turns a brush around.
- A job lays dabs for some 25 ms, then hands the scene the stroke so far with the command `sculpt_stroke`, as a drag: one step of undo, and after a crash the scene has the part that was there. The next job goes on.
- What a stroke left is given to `sculpt::keep` *before* the command, so the node finds it and plays nothing. Of a stroke that grows only the last three states stay.
- A stroke goes over the surface as it was when it began, or Draw would climb its own hill. A brush that takes things along (`pulls`) follows the hand beside the screen instead, from where it took hold.
- *Take the Sculpt Off* makes an object of the sculpted shape without the one below, by two ordinary steps, so both can still be changed. The one below is made larger for it, by a hundredth of the smallest brush, or a skin without thickness would be left.
- *Ctrl+Shift* and a click draw a straight stroke from where the last one ended; *Shift* alone smooths. Where it ended is kept in the object's space, and forgotten with the tool or another object.
- How the brushes are set is kept with the preferences (`Sculpts::keep`), not in the scene, so undo never changes it.
- Strokes go into the object's last step while that is a *Sculpt*. An object that was scaled unevenly since then gets a new one.

## Measuring the window

Three clocks, because a window whose thread always answers can still stand still:

1. **Longest stop.** A thread asks the window's thread for a sign of life every 5 ms, through the toolkit's own way to wake it.
2. **Longest gap between two pictures** reaching the screen while something changes. Counted when the card has finished one.
3. **From an input to the first picture that shows it.** A picture knows when the first input it answers came in. An input that drags something is answered only by a picture whose shapes have that change (`core::Answers`): commands are counted
   (`Desk::asked`), and what the view shows knows up to which one it goes (`Parts::has`), also while newer results
   or meshes are on their way: under a hand that goes on they always are.

What they do not say: the panels follow a changed scene a moment later, and so does the view after a change that is no drag. And a finished picture still waits for the screen's next refresh.

**One picture at a time.** The next one is begun when the last is on the screen (`VK_KHR_present_wait`), so it shows the newest input and never stands in a line. A picture
that takes the card longer than a refresh is followed as soon as the card is done, and so is every picture where the driver can't tell. While shapes still come or edges get smoother, the old
picture is drawn again and again; after each new one that waits up to a refresh, so a window that moves has the next turn.

`core::Clocks` has all three. `core::Trial` says what the hand does, for how long, and writes the table; the window plays it through the way real input comes
in (*Window > Speed Trial*, `orrastra --trial`, or `orrastra --trial FILE` with a scene of one's own). `orrastra --trial --cuts` plays 57 cases of cutting on the practice panel (*File > Practice Panel*) instead: with 0 to 50 cuts on it, seen whole, close and flat, and says for each whether the picture keeps up with the hand: within 25 ms usually, and 33 ms in 99 of 100. A part lasts until its scene is open, and when it doesn't open the trial stops, says why and ends with code 1. Same scene (*File > Storage Hall*), same size, and judged by the plan's pass list: nothing above 0.1 s while the bay opens, all 5,032 nodes panning at 60 pictures a second.

## The performance log

Once a second Orrastra writes down how busy the PC was and what it was doing itself (`core/performance`), so a slow moment can be explained afterwards. The old app used a tenth of the processor in a render, and nobody could see why.

- **What is in a line:** processor and card, of all programs and of Orrastra alone; memory on both; disk; pictures and the three clocks above; how many workers had something to do, and at which kinds of work; the commands that ran, those of scripts too; whether a simulation runs beside the window;
  what the card worked at; what each panel took the window's thread, for a picture and at most; and, when there is work for a whole second and neither processor nor card is busy, why: too few workers have something to do, or the work waits for memory, for the disk, or for the card or each other.
- **New work gets in by itself.** Whatever runs as a job or as a part of a `gpu::Work` in the window is in the log. Whoever adds long work of another sort has to see to it that it is.
- **No names of the person's.** A job has a `JobName`: the kind of work, which is a text of the program, and what people see besides, such as a file. Only the kind can get into the log; tools of add-ons are only "add-on tool".
- **Where:** `performance` in the folder of this PC (`core::Folders`), a `.csv` file for each run of the window, and for each of `orrastra-run` that takes 5 seconds or more. Of both sorts the last 100 are kept, 25 MB at most. Nothing is sent. *Copy Report* has the last minute, the slow moments of the last hour and, after a crash, the last minute before
  it. *Window > Speed* shows the load too. *Performance Log* in the preferences turns the file off. While nothing happens there is one line a minute. The speed trial adds a table of it.
- **The load comes from the system:** on Windows from the counters its Task Manager shows, whoever made the card. On Linux the card's load is not known. The column `log ms` says what the log itself took.
