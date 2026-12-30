# Stage 2, the foundation: design and split

What stage 2 builds, how, in which pieces, and how we know each is done. [DESIGN.md](DESIGN.md) says how things are now. A piece that is
finished moves its part of this file there, shortened to what is true, and takes it out here. When the stage is over this file goes.

The stage passes when (the plan, section 7):

1. every old test scene opens with the same data, and node results match the old app's
2. a generated scene bigger than the PC's memory opens, moves and saves without passing the memory budget
3. killing the app in the middle of an edit, a save or a simulation loses at most the last minute of work

**How point 1 is read** (the owner's choice, December 30, 2026). 198 of the 524 old node types are worked out in this stage: values and text (98), points, curves and copies (45), curves
and smooth surfaces (9), shapes with their mesh (36), zones and output (7), things that move by themselves (3). Of the 644 nodes in the 20 old test scenes that is 379. Three scenes are then worked out in full, two have no nodes (only clothes), and 15 show "not here yet" somewhere. The other 326 types are hair, land, water, people, paint and the like, which the plan builds in stages 3 to 5. Until
then they keep all their data and show "not here yet". A list in the repo says for every old node type and command which stage brings it or that it is
dropped, and a test fails when one is missing from it, so none is forgotten.

## The choices

### Objects have a place of their own

In the old app, and still in ours, an object is the last node of a chain, and moving it changes a node or adds one. That is why its origin, Apply, Set
Origin, parents and copies needed a special case for each kind of shape. So:

- **An object** is a record of its own: the node that gives its shape, its **place** (location, rotation with its mode, scale, and the small extra
  "delta" of each), its **origin** (a point of the shape and three directions: it stands at the location, and the object turns and scales about it), parent with the inverse kept at parenting, locks, groups, what is seen where, and its look.
  A point `p` of the shape stands at `kept * (location + slant * rotation * scale * axes⁻¹ * (p - origin))`, with the delta added to each, then goes through the parent, then through the constraints from first to last, as in Blender and the old app. This order is written once, in `scene/places.rs`. `kept` is the parent's inverse from the moment of
  parenting, a full 3 x 4 matrix. `slant` is a 3 x 3 matrix, nearly always one that does nothing: what a rotation and a scale can't hold. It sits inside the location, so the location is always where the origin stands and a typed move goes straight.
- **Several objects can use one shape,** each with its own place, origin and look. A tool that changes a shared shape says how many objects it touches, or makes a copy of its own first when asked to.
- **An origin is set once and stays.** A later cut never moves it. The old app took the middle of the box as it was at the moment, so opening an old scene works that middle out and writes it down.
- **Set Origin** changes origin, location and, for turned directions, rotation, and never the shape. **Apply** of a rotation or a scale adds a step to the shape, so a bevel made afterwards is
  even, and sets the place back; a plain solid takes a scale into its own size. Neither moves anything on screen, children included. A turn and an uneven scale together can make a slant, which no place can hold. So the step of Apply
  holds a full matrix, and unparenting, or Set Origin with turned directions under an uneven scale, leaves the rest in `slant`. The sidebar then says "slanted", and Apply takes it into the shape.
- **An old "place" step becomes the object's place** only when all of this is true: nothing but this object uses it; it is the last step; its pivot has no keys or expression (origin = pivot, location = translate + pivot, keys move along); no expression or
  script names its settings. Otherwise it stays a step of the shape and the place starts at zero. `field_move` is a motion and always stays. What else the file said about the removed node (its name, unknown settings, notes, its spot in the editor) stays with the object, under `from`.
- **Uneven scale.** Rays are followed in the object's own space. Whoever needs a distance from outside takes the smallest scale as its factor. Zero may be typed or keyed: the object is then not there to see or to hit, nothing divides by it, and Apply and parenting to it are refused in words. A mirrored object turns its outlines and faces round.
- Angles stay as typed, also past 360 degrees. **Constraints** are kept in the object's record by piece 1 and worked out by piece 9.
- Places are 64-bit in meters. A shape's own numbers are 32-bit around its own middle, and drawing is relative to the eye, so a town of many
  kilometers stays steady close up. Land and towns are never one shape: 32 bits are 1 mm coarse at 16 km.
- An object's settings are described like a node's, so the sidebar, keys, expressions, scripts and checks need nothing new.
- **Refused, with the list of what is in the way:** Apply on an object with keys on its place. The keys can be converted when the person says so (piece 9).
- **What is picked** is a list of objects in the order they were picked, plus the **active** one, which may be none of them. Nodes picked in the node editor are a
  list of their own. A picked thing can have a part (a point, an edge, a face, a step of the shape): stage 4 fills that in, and nothing has to be renamed for it. Undo puts back what was picked when the change was made. Picking alone is no undo step; it has a short history of its own.
- **Adjust Last Operation.** A step of undo keeps its command and inputs, so it can be run again with other numbers from the state before it. Undo ends at the moment a file was opened.
- Lengths are stored in meters, angles in degrees as in old files. Units are how numbers are shown and typed. All fields take units and sums (`2m + 3cm`, `1/3`, `45d`).

### What must be right in the first file

Every later format has a step that converts, so a missing setting is no harm: it is added when its tool is built. What no step can add afterwards is what the old file never knew. The checklists name more than 200 such wishes; they come down to these:

- **Everything has an id that never changes; its name is only a label.** Objects, nodes, collections, materials, outside files. All references, keys, expressions, picks and seeds go by id and are shown by name. In an old file the old name becomes the id, so parts we don't
  understand yet still point at the right thing after a rename. A new id is 128 bits of chance, drawn before the command and handed to it as an input, in a form no old name can have. Duplicate, paste and bring in give new ids and rewrite all that points at them.
  Parts we don't understand can't be rewritten: they come along unchanged, are marked, and may still point at the original.
- **One way to point at something:** the id, the setting or the part in it, and where it was last. For a part of a shape also the point at rest, which decides when a cut has split a face in two or an edge exists twice. When the part is gone, whatever pointed at it stays at the last place and is marked. Nothing is ever attached to something else by a guess.
- **Parts of a shape have lasting names.** A step of a shape is a node, so it has an id. A face is the step that made it, which side of its solid (for a drawn outline: the id of the point it starts at), and which copy; an edge or a seam is its two faces (or the two steps that meet). Each point of an outline has an id, given when it is made; an old file's points get theirs in order on opening, the same every time. The running number of a corner or triangle is never kept. A place *on* a surface (paint,
  hair roots, pins, a rule for where a cut hangs) is a face with a place on it, plus the point in the shape's own space at rest.
- **A stored stroke** keeps place, pressure, tilt, turn and time of each point, in the shape's own space. Undo keeps changed blocks and never plays strokes again.
- **Numbers keep what was typed:** the rotation with its order, 720 degrees, a formula. Each setting declares its unit (length, angle, mass, time, ...), its hard and soft limits and its default. A shape's lengths are in its own space, as in Blender, so objects of different scale can share it; the sidebar says when an object is scaled and what a length then is in the world. An object's location is in real meters.
- **Keys** stand at frames that may lie between frames or below zero, hold any kind of value (yes and no, words, lists), and are kept for a setting's path in a record of its own, an *action*, not in the object. The path counts from the thing the action is used on, so one action can serve two. So takes, layers and shifting everything in time have a place.
- **What a person made, what was generated and what was worked out are kept apart.** A hand edit says so. A result knows what it was made from.
- **A path to a file is a kind of value of its own,** with the way from the scene, the full path, size, date and sum. So a scene can list its files without working anything out.
- **Whatever came from outside** keeps where from: file, the id in it, the options used.
- **What belongs to the scene and what to the person:** units, frame rate, cursor, own orientations, saved picks, rulers and color are in the scene. Where the views look, the frame and open rows are in the file too, in a part of their own outside undo. The layout of panels, keys, theme, folders and limits belong to the person on this PC.
- **Hand changes to generated things** (one plant, one house, one broken piece) hang on that thing's lasting id, so new settings or a new neighbor don't move or drop them.
- **Anything with an id can carry settings of the person's or an add-on's own,** under that name, kept also when the add-on is missing. A script kept in a scene is data.
- **Order is data:** several wires into one input, children, collections, steps, layers.
- **A setting may hold a color ramp or a curve** as its value, like any other.
- **A setting is shown only when something reads it.** The old app showed and saved some that did nothing.
- **A shape's limits are the file's own,** never those of the drawing: any number of steps.

A new tool that needs something of this kind changes this list first.

### Results

- **A result is data in blocks.** Kinds: numbers and text, a formula (below), a shape (recipe), geometry (points, faces, curves as columns), copies (a thing and a
  column of places), a list. Everything counts in 64 bits.
- **A column is a list of blocks** of at most 65,536 rows. A node that changes one column shares the others.
- **A formula is data:** a short list of steps over columns. `value` wires carry one, not numbers, as in the old app and in Blender. One evaluator runs it over
  a block of rows, so a formula on a billion points needs memory for a few blocks. Materials use the same formulas later, on the card.
- **Two sorts of node functions.** *Row by row* ones get one block at a time and work at any size. *Whole* ones need all of their input (nearest
  neighbor, sorting) and say so beforehand; when that doesn't fit in the budget, the node says in words how much it needed. It never tries and crashes.
- **Descriptions stay data** (the table in `scene`). `nodes` adds for each type a function, the version of its code, and what else it reads: the frame, a file, the camera, its own name.
  The function gets those and nothing else.
- **Keys** as in DESIGN.md: BLAKE3 of type, code version, settings at this frame, keys of the inputs, and what the type declared. The node's name is not in it, unless declared, so
  two equal nodes share a result.
- **Who wants something says what and how urgent:** under the hand, in view, for a panel, ahead. Only what is wanted is worked out. A new scene version compares nodes by
  pointer (50,000 nodes: 3 ms, a million: 62 ms, measured, on a worker), and drops wants whose key changed.
- **A forgotten code version** would give old results from the cache without a word. So a test keeps the sum of each type's answers beside its version, and fails when one changes without the other.
- **A graph can be worked out in part, with something given from outside:** the turn of a loop, the piece, a group's inputs, the frame before. What is given is in the key. Loops, groups, assets and simulations all are this.
- **A setting's value at a frame** comes through one place, where keys and expressions are asked. An expression that reads another node's setting makes that node count for the key, though no wire joins them.
- **Rows and copies have a lasting id,** made from the seed and the number they were born with and carried along. A join mixes in which input a row came from, so no id is there twice. Picking one house, changing one copy and following a point through a simulation go by it. A change to one copy is kept by its id.
- **Things made beside a result** (its box, its count, its levels) have keys of their own and are read without loading it.
- **A failed node** turns red with its reason; what comes after it says which node it waits for; the last good picture stays, marked as old.
- **One set of threads.** A big node hands out its blocks through the same workers, and does pieces of that same node, and of no other, while it waits. So nothing waits in a circle, and stopping stays quick.

### Memory and disk

- **Block:** up to 4 MB, usually about 256 KB, named by the BLAKE3 of what is in it, never changed. Big things share blocks: a stroke on a sculpt writes the blocks it touched.
- **Packs, not a database and not a file for each block.** Blocks are written one after the other into a pack file, each with its length and checksum. A torn end is seen and left
  out. A finished pack gets a list of its blocks at the end and never changes again; a missing list is made by reading the pack. Blocks never change, so nothing a database is good at is needed; a hundred thousand small files are slow on Windows, and one file
  that changes all the time is bad for backup and cloud folders. A process writes only its own packs and reads all, so simulations can write beside the app.
- **"Result by key"** is the one thing that grows: a log for each process in the cache, read by the others. The worker tells the app of a finished frame over their pipe. Another Orrastra looks at the logs again when it misses something, once a second at most. The cleaner writes the log anew without what is gone.
- Compressed with zstd level 1 when that saves a tenth, otherwise as they are: on plain floats it saved 10% and made reading four times slower than checking the sum.
- **Two places.** The *cache*, in the person's own folder: results by key; may be deleted at any time; 100 GB at most, and it always leaves 15% of the drive free (Preferences).
  Its packs are at most 64 MB. The one not used for longest goes first, whole; one process cleans at a time. Files are opened so that Windows lets them be deleted, and never mapped. Whoever finds a pack gone takes it as "not there" and works the result out again.
  The *kept* data: beside the scene or in its session folder. **It is never deleted by itself,** because nobody can know who else names it: a copy made in Explorer, another PC. *Clean Up Data* does it when the person asks, and writes the packs anew from what the scene and its older versions name; the app says when that would save much.
- **Each save writes one new pack** and closes it, before the scene file that names it. So every kept file is written once.
- **A stranger's scene** puts nothing into the cache. Its blocks prove themselves by their sum; its keys do not, and count only for its own pinned results.
- **One budget for memory**, half of the PC's by default, for blocks and what is made of them. Rules, so that it can't lock up or starve:
  - A job says beforehand how much it will hold. It is asked when the job is picked: one that can't have its share is not started, so no worker thread ever waits for memory.
  - The blocks of a big node work under that node's share and never ask themselves.
  - A job that needs more than it said may try, never wait. On "no" it gives everything back and starts again with more, or fails in words. An ask over the whole budget fails at once.
  - Once a big ask waits, later ones that are not more urgent don't pass it.
  - The Python and simulation processes get a share handed to them.
- What was not used for longest goes first. Outside the budget, and measured: the recipe (about 0.9 MB for 1,000 nodes), what undo keeps of it, the lists of the panels. Until piece 21 brings levels, the view shows the nearest things that fit and says how many it left out. **One for the card** from
  what the driver says is free. Going over either means less detail, never a crash.
- Nobody has traced what filled 32 GB in the old app with the owner's bay. Reading its code gives four suspects: every played frame kept without limit, results without a limit in bytes,
  undo without one, and several whole copies of the scene. Here undo has its own limit and the rest is in the one budget, and piece 5 measures the bay again.
- **Undo** keeps 1,000 steps, or as many as fit in 1 GB beside the budget (a quarter of the budget where that is less), and says when it forgets. Its big blocks may lie on disk in the session; the 1 GB counts memory.

### Bigger than memory

- **Levels.** A big result gets a tree over space: each branch has its box, its size and a coarser stand-in; the leaves are the data. It is made once, beside the result, block by block. The old app's
  order and choosing code in Rust (`lodsel.rs`, `simplify.rs`) are the start.
- The view asks for the branches that matter at this camera, on the card first, then memory, then disk. What is not there yet shows its stand-in; the picture never waits.
- Copies are one thing and a list of places, with levels too, so a forest is a few trees and a list.
- **The recipe itself stays in memory.** A million nodes are under 1 GB. Beyond that, and for a living town, a **linked scene**: a scene file used as one object in another. Its results come from the cache; when
  they are not there, a worker loads its recipe, one linked scene at a time, works them out and lets the recipe go. A linked file that changed is noticed, by date and size and then by its sum. A circle of links is refused. This is what becomes of the old app's scenes inside scenes. Old references open as links; stacked layers stay in the file, marked "not here yet".

### Files

- **Our own format and ending: `shot.orrastra`.** Opening `shot.orrun` and saving writes a new file beside it and never touches the old one, so the owner goes on using both apps. The text stays JSON with unknown parts
  kept. Formats count from 1 under our own name, so a later format of the old app can't be mistaken for ours. Every change of format brings a step that converts the one before, on plain data, in a file of its own; it gets its number when it merges, so pieces side by side don't meet there. Saved scenes of each release are kept and must open.
- **Big data lies beside it** in `shot.orrastra.data`, in packs. A text of more than 64 KB in a setting goes there and is named by its sum. Most scenes are one file. Save writes only blocks that are not there yet, then the scene file, whole, then swaps it.
  Older versions share the blocks, so ten of them cost little. A scene from elsewhere never runs a script by being opened.
- **Pack Into One File** for sending: the scene, its data and the files it uses in one zip; opens the same way.
- **Files a scene uses** (imports, sounds, characters) are kept with their path both from the scene and in full, size, date and sum. A missing one is a list with *Find*, which looks through a folder by name and sum and mends all of the same folder at once. Nothing is lost while one is missing. A scene copied without its data folder is the same case, and says so.
- **Pinned results.** A node can be told to keep its result as it is. The result is saved with the scene and used whatever the code or settings do later. *Bake* and "this old town must look exactly the same" are both this.
- **Bring in from another scene:** objects with all they need, as a copy or a link. Copy and paste between two open Orrastras is the same thing through the clipboard.

### Never lose work

- **A journal of what changed, not of commands.** DESIGN.md had commands in mind. Replaying them would run the very command that crashed the app, and needs the same version of every command. So each undo step writes which settings, objects
  and wires changed, as they were and as they are, with its name and who did it; going back is an entry too. A step notes what it touches while it is made, so nobody has to find it again. The journal's own thread writes it.
  Entries are in the form of the scene file, with its format number, and go through the same format steps: an update between crash and start does no harm. Big settings go by their sum.
- Written after each step, and handed to the system at once: a crash of the app loses nothing that was written. Forced to the disk once a second: a power cut loses about that. New blocks go first, then the
  entry that names them. **While dragging** once a second, and the last entry of a drag counts for all of it; a drag of more than 1 MB is written every 10 seconds and when it is let go.
- **Every five minutes, or when the journal is longer than the scene, a whole copy** by a worker, then a new journal. That is the autosave. The new journal begins only when the copy is whole on the disk; the last copy and
  the older journals stay as long as undo reaches into them. So undo goes back past a copy, and a damaged copy costs nothing: the one before and its journal still give the same. The person's own file is never written by it.
- **A session folder for each open scene:** where it came from, the copy, the journal, its own kept data, and a file that stays locked while the app lives. A folder whose lock is free is a crash. Start offers *all* of them with name, time and picture,
  and the undo history comes back too, with what was picked at each step, the frame, the view and the place in undo. The recovered scene opens as unsaved changes of the original. Closed sessions stay 7 days under *File > Older Versions*, beside the kept saves.
- Sessions live in the person's local app folder, not beside the scene and not where a cloud folder copies. When Windows shuts down, the whole copy is written at once. A scene that crashed the app while opening is not opened again by itself.
- **Someone else changed the file on disk** since it was opened (another Orrastra, a cloud folder, another PC): Save asks first, and keeps theirs.
- A full disk or a lost drive: said at once, tried again, and work goes on.
- **A simulation runs in a process of its own** and writes each frame into the packs when it is done, and at least every 10 seconds how to go on. After a crash of either side it goes on from the last whole frame. A changed setting gives other keys, so
  no wrong frame can be shown.
- **A lost card** (driver reset): everything on it is made again on a new `Card`. The window goes on, scene and jobs notice nothing. After three losses in a minute it stops trying, saves the session, and says so.

### Scripts and AI

- The commands stay the one way in. Each says what it does: reads, changes the scene, touches files, goes online, can't be taken back. What an AI may do goes by that. New: **big data** (a result's columns) reaches Python as shared memory it can read, and goes back through a command. **Limits** on memory, time, output and number of calls, which the person can raise.
- **Scripts that an AI writes** run in Monty, a Python written in Rust that has no way to files, network or programs. The old app uses it already. It runs in a process of its own with limits and gets the same `app`. The person's own scripts stay in
  full Python. To try first: that `app.move(...)` works in it and that it runs on Windows. If not: our Python in a Windows app container.
- **Outside AI** connects by MCP to a small program, `orrastra-mcp`, that ships beside the app. It speaks MCP on one side (the `rmcp` crate, pinned; both the 2026-07-28 protocol and the one before) and our own pipe on the other. The pipe is open to this user of this
  PC only. There is no network port, because any web page could try one.
- It has five tools: search commands and node types, read the scene, run a script, look at the result, take back. A script is one undo step. *Take back* only undoes the AI's own last step: when the person did something since, it says so.
- Off until the person turns it on. While it is on the window shows it, and lists what the AI did, step by step, each with *undo* and *show*. It can't open, save or delete files.
- **Paths.** A node that reads a file would let an AI read any file. So a script of an AI may only name files that the scene names already or that lie in the scene's folder. It writes only new files there, never over one that exists, and never the scene, its data or its older versions. This holds in every setting and every command that takes a path. Anything else asks the person, on
  screen, each time. What a scene or a file says (names, notes, text) is handed to the AI marked as content, not as something to follow.

### When a result is "the same"

Settles the open point in DECISIONS.md for data and nodes.

- Counts, order, kinds, names, text, whole numbers, on and off: equal.
- Numbers: within 0.00001 of the biggest value in their column, and places also within 0.01 mm, or 0.000001 of their own size where that is more, so one huge value hides nothing. The old answers hold 7 digits and the old app mostly worked in 32 bits.
- Shapes: the surface within 0.01 mm, or 0.00001 of the size where that is more; inside is inside. Far from the surface a distance is a guide, and only its sign counts.
- Randomness: old nodes draw from NumPy's generators, whose method is published and fixed. We write the few we need ourselves (seed sequence, PCG64, and its uniform, whole, normal and shuffled numbers) and check them
  against NumPy's (one old node, Randomize Objects, uses Python's own generator; it comes with simulations), because a scatter with other points is another picture. Finished towns and landscapes are still pinned, as the plan says.
- A difference on purpose, or a bug of the old app we don't copy, goes in one list with its reason. A test reads it, the reviewer checks it, the owner judges it when it can be seen.

## Checklists

**Small things are part of done.** The old app missed many little things, such as setting origins, that make a 3D tool sturdy. Every piece names its checklists. Its pull request goes through
them line by line: *works*, *not needed because*, or *comes with piece or stage X*. A reviewer tries five lines at random, and an empty answer blocks. Where a list and this file disagree, this file is asked first, and the answer goes into both.

The lists are in the project's shared files, `orrastra/tool-details/`, one for each area, each line with an id, where it comes from, whether the old app had it, and its stage. A line marked "stage 2" belongs to the piece below. A line that "needs a place in stage 2" is answered by *What must be right in the first file*; the piece named under "makes room"
shows with one made-up example each that its data can hold it.

| List | Its stage 2 lines go to | Makes room for the later lines |
| --- | --- | --- |
| 01 Objects and placing | 1; O-039, O-045, O-110, O-111 to 14; O-048 to 15; O-106 to 16; O-060, O-121 to 9; O-014, O-085 to 6 | 1 |
| 02 Selecting, undo, numbers | A to D and J to 14; E to 1, but S-058 to 7; G to I to 15, but S-070 to S-072, S-086 to 14; K, L to 17 | 1, 14, 15 |
| 03 Files and scene list | A, E, F, F-108 to 6; B, C, D to 7; F-099 to 6; G to 1; H, I, J, F-158 to 16, but F-085 to 14; O to 17, but F-148 to 13; P to 13, but F-155 to 17 | 1, 6 |
| 04 View and window | V-001 to V-023, V-025 to V-052, V-057 to V-059, V-063, V-067 to 18; V-053 to V-056 to 14; V-079 to 3; V-080 to V-089, V-122 to V-129 to 19; V-090 to V-101, V-116, V-117, V-130 to V-138 to 17; V-102 to V-115, V-118, V-119 to 15; V-139 to V-178 to 12 | 12, 15, 18 |
| 05 Cutting | C-137, C-138, C-194 to 11 | 11 |
| 06 Points, faces, curves | none | 11 |
| 07 Sculpting, painting, materials | P-069, P-070 to 1; P-072 to 7; P-124, P-141 to 1; P-125 to 6 | 6, 11 |
| 08 Light, camera, rendering | R-054 to 6 | 9 |
| 09 Animation | none | 9 |
| 10 Cloth, hair, simulation | none | 20, with 11 for places on a surface |
| 11 World and breaking | W-051 to 10; W-058, W-136 to 2; W-127, W-128, W-141 to 5; W-074 to 6; W-137 to 1, as O-120; W-129 to W-133, W-140 to 21 | 10, 11, 20, 21 |
| 12 Scripts, AI, sound | all to 13 | 9, 13 |
| Lines added at the end of 01 to 10 | S-146, S-151 to 7; F-161, O-124 to 16; S-144, V-198, V-201 to 14; S-141, S-142, S-147, S-149, S-150, V-185 to 15; V-179, V-180 to 18; V-184 to 17; V-186 to V-192 to 12 | O-125, F-159, F-163: 6; A-149: 9; A-156: 11; T-159, T-164, T-173: 11, 20 |

A list that arrives or changes later gets its line here before the piece it falls to starts.

## The pieces

One pull request each. **One writer for each part of the code**; otherwise as many side by side as the table allows. A file outside one's own part gets only the lines that connect it.

| | Piece | Own part | Needs |
| --- | --- | --- | --- |
| 1 | Objects | `scene`, `core/commands/`, `core/edit.rs`, `window/side.rs` | |
| 2 | Results | new `jobs`, `store`, `geometry`, `nodes`; `view/parts.rs`, `view/body.rs` | |
| 3 | Lost card | `gpu`, `view/viewer.rs`, `app` | |
| 4 | More old answers | `tests/old-app` | |
| 5 | Memory and disk | `store`, `jobs` | 2 |
| 6 | Scene files | `scene` files and steps, `commands/files.rs` | 1, 2 |
| 7 | Never lose work | `core/journal.rs`, `core/desk.rs`, start of the window | 1, 2 |
| 8 | Values and expressions | `nodes/values`, `nodes/language`, `geometry/formula.rs` | 2 |
| 9 | Keys, time, constraints | `nodes/channels`, `scene/places.rs`, new `window/time.rs` | 1, 2 |
| 10 | Points, curves, copies | `nodes/points`, the rest of `geometry` | 2 |
| 11 | Shapes | `nodes/shapes`, `field` | 1, 2 |
| 12 | Node editor | `nodes/zones`, `commands/nodes.rs`, `window/nodes.rs` | 1, 2 |
| 13 | Scripts and AI | `core/python.rs`, new `mcp` | 1, 2 |
| 14 | Picking and tools | `window/view.rs`, `core/tools.rs`, `commands/select.rs` | 1, 2, 3 |
| 15 | Numbers | `ui`, `window/form.rs`, `window/side.rs` | 1 |
| 16 | Scene list | new `window/list.rs`, `commands/collections.rs` | 1 |
| 17 | Preferences, keys, messages | `window/bars.rs`, new `window/preferences.rs` | 1, 2 |
| 18 | Looking around | `core/look.rs`, new `window/navigate.rs`, `window/overlays.rs` | 1 |
| 19 | Panels and windows | `window/lib.rs`, new `window/layout.rs`, `app` | 1, 3 |
| 20 | Simulations | new `core/worker.rs`, zones of simulations | 5, 7, 8, 9, 10, 12 |
| 21 | Huge scenes | `view`, `gpu`, linked scenes | 3, 5, 6, 10, 11 |

Lists that many pieces add to (node types, the list of 524, DECISIONS, WORDS, `about.toml`) have one entry a line, sorted. An expression in a setting is asked for by piece 9 and worked out by piece 8; piece 2 fixes that call.

**Order.** First 1 to 4, side by side. When 1 is in, 15, 16, 18, and 19 once 3 is in. When 2 is in too, 5 to 14 and 17, side by side with them. Piece 2 keeps the call that says what a ray meets, which 18 uses. Then 20 and 21. Then the clean-up pass, and the owner tries the build. 1 and 2 are the shared interfaces: they get the core design review by Fable before anything is
built on them, and 1 merges before 2.

**Reviews.** Second review by Fable for 1, 2, 3, 5, 6, 7, 9, 14, 20, 21, and for the sandbox, the pipe and the paths of 13.

**Tests.** All checks on GitHub stay under 10 minutes together. Node answers are data run by one test for each family, so a hundred node types are one quick test. A piece that adds more than 30 seconds to a job makes something else quicker or splits the job. Long runs (a
scene bigger than a real PC's memory, a hundred kills) are a program run by hand at milestones; the short form of each runs on every pull request.

### 1. Objects

*A person can* move, turn and scale any object about its origin, set the origin, apply, clear and lock, parent and unparent keeping the place, group, hide, pick in order with an active one, type numbers with units and sums, and change the last thing done or do it
again, in the view, the sidebar and scripts.

Object records, ids, collections, picks and undo steps as above; the step from old chains to places; Apply of a scale works on plain solids here; the general step comes with piece 11. `commands.rs` split into one file for each area, so later pieces don't meet in it.

*Passes if* every old scene shows every object where the old app has it, within 0.01 mm, at frame 0 (piece 9 does the same with keys, expressions and constraints); Set Origin, Apply, parent and unparent move nothing on screen, also with several objects on one shape, and with turned directions under an uneven scale, also with turned, stretched and mirrored parents and children; each is one undo step; renaming anything breaks no reference, known or not; 50,000 objects keep every command under 1 ms and
long ones under 50 ms.

### 2. Results

*A person can* open a scene and see shapes appear together from all cores, change one and see only that one worked out again, and read on a node why it failed.

The four crates in their small form: jobs moved out of `core` with sharing of work; blocks and packs written and read, no limits yet; geometry columns and formulas; the engine with keys, wants, errors, stopping, several outputs, muted nodes, wires that change
kind, parts of a graph with things given, and settings asked at a frame; reading and writing block by block from the first day; lasting ids; boxes and counts beside results. The view draws results, and its own walk through nodes goes. One node of each
sort is built in full, as the pattern for the families: a value, a row by row and a whole geometry node, the shapes the view draws today.

*Passes if* the picture is the same as before; results are the same bytes with 1 thread and with 16; one change in the hall works out only what hangs on it; stopping takes under 50 ms; what is under the hand begins within
5 ms while a thousand jobs for later wait; a failed node, and what hangs on it, say why; the row by row node makes a column four times as big as the memory it may hold; the speed trial is no worse.

### 3. Lost card

*A person can* go on working when the graphics driver resets.

*Passes if* a card made to fail in the middle of drawing, sorting shapes, resizing and opening is replaced each time without closing the window, with the same picture after it, and Vulkan's checker is silent. On a real card once, with Windows' own driver reset (Win+Ctrl+Shift+B).

### 4. More old answers

What the old app gives beyond default settings, for the 198 types: every choice of every setting, two values of each number, frames 0, 1 and 24, real things wired in, wrong ones too. A table of expressions and Point Code with their answers, errors included. Key curves of every kind at fractions of frames. Random
numbers. Object places with parents, origins and constraints. A scene with bricks, one with references, one with a node asset. And the list of all 524 types and 749 commands with the stage that brings each.

*Passes if* every type has answers with other things than its defaults, every choice of every setting is there at least once, and every type that can refuse has one refusal, all counted by a test that fails below that; two runs with different hash seeds agree; everything is made by script with nothing private in it, and it adds less than 10 MB to the repo.

### 5. Memory and disk

*A person can* close a heavy scene and open it again without waiting for it to be worked out again, set how much memory and disk Orrastra uses, see what it uses now, and clear it.

*Passes if* with a small recipe and a budget of 256 MB, 2 GB of results are made, read back in random order and stay right while the whole process stays under the budget plus 300 MB; a pack cut off at any byte loses only its last block; a changed byte is noticed and worked out again; two Orrastras share the cache, and go on when it is deleted under them, on Windows too; with every thread busy and a budget
for one job, a thousand jobs of random size all finish; a
full disk is said in words and nothing else happens. The owner's bay is measured on the owner's PC.

### 6. Scene files

*A person can* open old scenes and save them as new ones with the old file untouched, find missing files, open an older version, bring objects in from another scene, copy and paste between two windows, and send a scene as one file.

*Passes if* all old scenes open with the same data and go through save and open unchanged, unknown parts included; a scene with 1 GB of data saves a small change in under a second; stopping the program at every step of a save leaves the old or the new scene whole; a file moved with
its folder still finds everything; a scene of a newer Orrastra is never saved over; a scene sent as one file opens on a clean PC with nothing missing.

### 7. Never lose work

*A person can* pull the plug and find the work again, undo history included.

*Passes if* a program that edits, drags, runs scripts, opens, saves and undoes is killed at 30 random moments, and each time what comes back equals the scene at most one second before; the same with the real `orrastra.exe` on Windows; the journal cut off at every byte, and a stop at every step of "whole copy, then a new journal", lose nothing
before that point; moving 50,000 objects writes under 10 MB, in under 0.2 s, beside the scene's thread; an entry that breaks on the way back is left out with a word, and the rest
is there; two crashed sessions are both offered; the scene's thread is no slower than before.

### 8. Values and expressions

*A person can* use every value and text node and type an expression into any number.

98 types; the one evaluator of formulas; one reader for old expressions, Point Code and the Expression node, with Python's grammar and number rules.

*Passes if* all answers are the same (rule above); a million made-up texts, up to the longest and deepest allowed, each end within 10 ms with an answer or a reason; a formula over 10 million points beats the old app on the same PC.

### 9. Keys, time, constraints

*A person can* set a key on any number, move through time, play, and make objects follow, look at and copy each other.

Key curves with every kind of in-between and their modifiers, on nodes and objects; the frame, play and a simple time bar; parents that change over time and the old app's constraints; the three nodes that move things. The full key editor is stage 5.

*Passes if* curves give the old answers at fractions of frames; every object of the old scenes stands where the old app has it at frames 0, 1 and 24; two objects that follow each other in a circle are refused in words.

### 10. Points, curves, copies

*A person can* build and scatter with these 45 nodes and see points, curves, meshes and a million copies in the view.

*Passes if* all answers are the same, scatters point by point; row by row nodes do 200 million points in a budget of 512 MB; every one beats the old app's time.

### 11. Shapes

*A person can* use the 45 shape, curve and surface nodes, and pick and measure what they make.

`field` grows from a list of solids to a full recipe (bend, repeat, mirror, shell, joins of joins), exact where it can be. The card draws what stage 1 draws; the rest shows through a simple mesh of its surface until stage 3 draws recipes in full.

*Passes if* all answers are the same; moving, turning and mirroring keep it exact; the distance never says more than the true one, so no ray can jump through a wall; the cutting test keeps its speed.

### 12. Node editor

*A person can* add, wire, cut, insert, swap, mute, group, frame, note, copy and paste nodes, make a group into an asset of their own and open it, run part of a graph for each piece or many times, and look at what any wire carries.

*Passes if* zones, assets and groups give the old answers; pasted nodes keep their expressions and wires between them; 50,000 nodes still pan at the screen's pace at 4K, and how cards look from far away is shown to the owner, who wanted one look at every zoom in the old app; each is one undo step.

### 13. Scripts and AI

*A person can* write, run and stop scripts without losing one, add add-ons and take them out again, and let an AI help on the open scene, see each thing it did, and take any of it back, or turn it off and lose nothing else.

*Passes if* a script reads 10 million points in under 0.1 s; endless loops, 100 GB of memory and a flood of output or calls end with a plain message and the window keeps its pace; a set of tries to reach files, network, programs and other users' pipes all fail, a path set on a node, an import, an export, a link and a bake among them; two AI programs of both protocols connect; an AI's *take back* never
undoes the person's step.

### 14. Picking and tools

*A person can* pick by click, again for what lies behind, by box and lasso, by kind and by name, hide and isolate, and drag with typed numbers, axis locks and fine steps, past the edge of the screen. Escape always gives back what was there.

One rule for how every tool starts, shows, confirms and cancels, so each tool of stage 4 has it for free. What is under the pointer is found on a worker, never waited for.

*Passes if* its lists do; every tool there is goes through one test: cancel at each moment gives back scene, pick and undo as they were (only *Duplicate* leaves its copy, as in Blender, and says so), a confirmed drag is one step, and a change of nothing is none; a box over 50,000 objects takes under 50 ms; the window never waits.

### 15. Numbers

*A person can* click any number and type units and sums, drag it finely, change it for all picked objects at once, copy it, and put it back.

*Passes if* its lists do; a table of typed texts gives the right numbers ("5mm" is 5 millimeters: today the unit is read and ignored, and it gives 5 meters; comma and point both work); opening a field and leaving it never changes the exact number behind the rounded one; whatever a setting declares (unit, limits, default) shows without code of its own; differing values are shown as such.

### 16. Scene list

*A person can* keep thousands of objects in order: collections in collections, drag, rename, search, hide, lock, leave out of renders, and see why something doesn't show.

*Passes if* its lists do; 50,000 rows scroll at the screen's pace at 4K; every change there is one undo step.

### 17. Preferences, keys, messages

*A person can* find any command by name, change its key, set how Orrastra behaves, read again what it said, and stop anything that takes long.

*Passes if* its lists do; broken or newer preferences never stop the start; two commands on one key in one place are refused with both names; every command that can't run says why.

### 18. Looking around

*A person can* turn about what is under the pointer, zoom and slide without getting stuck, frame, look from the sides, walk, look through a camera, split the view in several, and use a pen, a touchpad, a 3D mouse or no middle button. Navigation starts as in Blender; the ways of Maya, 3ds Max
and Houdini are presets.

*Passes if* its lists do; a drag that turns the view never edits; looking close at 0.1 mm and at a whole town never loses the thing in sight; four views while dragging keep the pace of one at 4K.

### 19. Panels and windows

*A person can* arrange the panels, put them on other screens, find them again as they were, and use all of it at any text size, by keyboard, and in any language's letters.

*Passes if* its lists do; two screens of different scale show the same sizes; a window never opens out of sight; a broken layout file gives the usual one with a message.

### 20. Simulations

*A person can* play a simulation while working on, stop it, go on after a crash, and bake it.

Simulation zones in the worker process, with frames in the packs; the same way in for the solvers of stage 5. Played with moving points; no real solver yet.

*Passes if* killing the worker or the app at 10 random moments loses at most 10 seconds, and the frames after it are the same bytes as without the kill; a changed setting never shows an old frame; the window keeps its pace while it runs.

### 21. Huge scenes

*A person can* fly through, change and save a scene bigger than the PC's memory.

Levels, loading by camera, budget of the card, linked scenes, and a generated town of any size to try it with (*File > Town*). It is drawn plainly; the picture engine is stage 3.

*Passes if* with 512 MB of memory and 256 MB on the card, a town of 4 GB opens to a first picture in under 2 s, moves without a gap over 0.1 s, takes an edit, also of a single copy, and saves it, and never passes the budget plus 300 MB; the picture at rest is the same as without a budget. On the owner's PC, with leave, the same with a
town twice its real memory: 60 pictures a second at 4K while flying.

## What could prove this wrong

| If | Then |
| --- | --- |
| Moving old transform steps into places changes a scene | The step stays in the shape for that object, and its place starts at zero |
| The evaluator over blocks is slower than plain arrays on small things | Bigger blocks or whole columns below a size; the form of a formula stays |
| Packs grow in the cache faster than they can be cleared | A smaller pack; keys and blocks stay |
| Whole nodes meet inputs over the budget often | Sorting and nearest neighbor get a form that works from disk |
| Monty lacks what AI scripts need | The app container; the tools the AI sees stay the same |
| Loading can't keep up with the camera | Coarser stand-ins, then the block size (the plan, section 9), before stage 4 |

## Looked at (December 30, 2026)

- MCP 2026-07-28 dropped sessions and the opening handshake; programs without it still connect the old way. [Release](https://blog.modelcontextprotocol.io/posts/2026-07-28/),
  [safety of local servers](https://modelcontextprotocol.io/docs/2026-07-28/tutorials/security/local-server-security.md): being on this PC only is no protection for an open port.
- Monty: [how it is closed off](https://pydantic.dev/docs/monty/concepts/security/architecture/). The language is the fence, there is none of the system's, so it runs in a process of its own and what it asks is checked by us.
- [redb](https://docs.rs/crate/redb/4.6.0), a database in Rust: safe in a crash, but one changing file, for blocks that never change.
- [Growing and thinning sparse grids on the card](https://arxiv.org/pdf/2611.08665) (NanoVDB, 2026): very fast for whole changes, but all in the card's memory. For stage 3 and simulations, not for loading.
- Measured on a 4-core cloud PC with our own scene code: 50,000 box nodes take 46 MB, are written in 0.08 s and read in 0.18 s; a million take 743 MB, 1.7 s and 4.4 s. BLAKE3 4.2 GB/s, zstd level 1 0.5 GB/s in and 0.95 GB/s out on one core.
