# Stage 2, the foundation: design and split

What stage 2 builds, how, in which pieces, and how we know each is done. [DESIGN.md](DESIGN.md) says how things are now. A piece that is
finished moves its part of this file there, shortened to what is true, and takes it out here. When the stage is over this file goes.

The stage passes when (the plan, section 7):

1. every old test scene opens with the same data, and node results match the old app's
2. a generated scene bigger than the PC's memory opens, moves and saves without passing the memory budget
3. killing the app in the middle of an edit, a save or a simulation loses at most the last minute of work

**How point 1 is read.** 194 of the 524 old node types are worked out in this stage: values and text (98), points, curves and copies (45), curves
and smooth surfaces (9), shapes (35), zones and output (7). The other 330 are hair, land, water, people, paint and the like, which the plan builds in stages 3 to 5. Until
then they keep all their data and show "not here yet". A list in the repo says for every old node type and command which stage brings it or that it is
dropped, and a test fails when one is missing from it, so none is forgotten.

## The choices

### Objects have a place of their own

In the old app, and still in ours, an object is the last node of a chain, and moving it changes a node or adds one. That is why its origin, Apply, Set
Origin, parents and copies needed a special case for each kind of shape. So:

- **An object** is a record of its own: the node that gives its shape, its **place** (location, rotation with its mode, scale, and the small extra
  "delta" of each), its **origin** (the point of the shape that stands at the location and that it turns about), parent with the inverse kept at parenting, locks, groups, what is seen where, and its look.
  A point `p` of the shape stands at `location + rotation * scale * (p - origin)`, then goes through the parent.
- **Set Origin** changes two things, origin and location, and never the shape. **Apply** of a rotation or a scale adds a step to the shape, so a bevel made afterwards is
  even, and sets the place back; a plain solid takes a scale into its own size. Neither moves anything on screen, children included.
- Places are 64-bit in meters. A shape's own numbers are 32-bit around its own middle, and drawing is relative to the eye, so a town of many
  kilometers stays steady close up.
- An object's settings are described like a node's, so the sidebar, keys, expressions, scripts and checks need nothing new.
- **What is picked** is a list of objects in the order they were picked, plus the **active** one, which may be none of them. Nodes picked in the node editor are a
  list of their own. A picked thing can have a part (a point, an edge, a face, a step of the shape): stage 4 fills that in, and nothing has to be renamed for it.
- Lengths are stored in meters, angles in degrees as in old files. Units are how numbers are shown and typed. All fields take units and sums (`2m + 3cm`, `1/3`, `45d`).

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
- **A failed node** turns red with its reason; what comes after it says which node it waits for; the last good picture stays, marked as old.
- **One set of threads.** A big node hands out its blocks through the same workers, and does pieces itself while it waits, so nothing can wait in a circle.

### Memory and disk

- **Block:** up to 4 MB, usually about 256 KB, named by the BLAKE3 of what is in it, never changed. Big things share blocks: a stroke on a sculpt writes the blocks it touched.
- **Packs, not a database and not a file for each block.** New blocks go to the end of a pack file (at most 1 GB), each with its length and checksum. A torn end is seen and left
  out. Blocks never change, so nothing a database is good at is needed; a hundred thousand small files are slow on Windows, and one file that changes all the time
  is bad for backup and cloud folders. A process writes only its own packs and reads all, so simulations can write beside the app.
- Compressed with zstd level 1 when that saves a tenth, otherwise as they are: on plain floats it saved 10% and made reading four times slower than checking the sum.
- **Two places.** The *cache*, in the person's own folder: results by key; may be deleted at any time; 100 GB at most, and it always leaves 15% of the drive free (Preferences).
  The *kept* data: beside the scene or in its session folder; never deleted while any file, older version or session names it.
- **One budget for memory**, half of the PC's by default, for blocks and what is made of them. A job says how much it will hold before it begins, waits only while it holds nothing, and gives it back.
  What was not used for longest goes first. What is not in the budget is small and measured: the recipe (about 0.9 MB for 1,000 nodes), undo, the lists of the panels. **One for the card** from
  what the driver says is free. Going over either means less detail, never a crash.
- Nobody has traced what filled 32 GB in the old app with the owner's bay. Reading its code gives four suspects: every played frame kept without limit, results without a limit in bytes,
  undo without one, and several whole copies of the scene. Here all of these are in the one budget, and piece 5 measures the bay again.
- **Undo** keeps 1,000 steps or a tenth of the budget, whichever is less, and says when it forgets.

### Bigger than memory

- **Levels.** A big result gets a tree over space: each branch has its box, its size and a coarser stand-in; the leaves are the data. It is made once, beside the result, block by block. The old app's
  order and choosing code in Rust (`lodsel.rs`, `simplify.rs`) are the start.
- The view asks for the branches that matter at this camera, on the card first, then memory, then disk. What is not there yet shows its stand-in; the picture never waits.
- Copies are one thing and a list of places, with levels too, so a forest is a few trees and a list.
- **The recipe itself stays in memory.** A million nodes are under 1 GB. Beyond that, and for a living town, a **linked scene**: a scene file used as one object in another. Its recipe is only loaded when someone opens it; its
  results come from the cache. This is what becomes of the old app's scenes inside scenes. Old references open as links; stacked layers stay in the file, marked "not here yet".

### Files

- **Our own format and ending: `shot.orrastra`.** Opening `shot.orrun` and saving writes a new file beside it and never touches the old one, so the owner goes on using both apps. The text stays JSON with unknown parts
  kept. Formats count from 1 under our own name, so a later format of the old app can't be mistaken for ours. Every change of format brings a step that converts the one before, on plain data; saved scenes of each release are kept and must open.
- **Big data lies beside it** in `shot.orrastra.data`, in packs. A text of more than 64 KB in a setting goes there and is named by its sum. Most scenes are one file. Save writes only blocks that are not there yet, then the scene file, whole, then swaps it.
  Older versions share the blocks, so ten of them cost little.
- **Pack Into One File** for sending: the scene, its data and the files it uses in one zip; opens the same way.
- **Files a scene uses** (imports, sounds, characters) are kept with their path both from the scene and in full, size, date and sum. A missing one is a list with *Find*, which looks through a folder by name and sum and mends all of the same folder at once. Nothing is lost while one is missing.
- **Pinned results.** A node can be told to keep its result as it is. The result is saved with the scene and used whatever the code or settings do later. *Bake* and "this old town must look exactly the same" are both this.
- **Bring in from another scene:** objects with all they need, as a copy or a link. Copy and paste between two open Orrastras is the same thing through the clipboard.

### Never lose work

- **A journal of what changed, not of commands.** DESIGN.md had commands in mind. Replaying them would run the very command that crashed the app, and needs the same version of every command. So each undo step writes the nodes, objects
  and wires as they are after it, with its name, who did it and which step it takes back. The journal's own thread finds them by comparing two versions, so the scene's thread does nothing extra.
- Written after each step, or once a second while dragging, and handed to the system at once: a crash of the app loses nothing that was written. Forced to the disk once a second: a power cut loses about that. New blocks go first, then the
  entry that names them.
- **Every five minutes, or when the journal is longer than the scene, a whole copy** by a worker; the journal starts anew after it. That is the autosave. The person's own file is never written by it.
- **A session folder for each open scene:** where it came from, the copy, the journal, its own kept data, and a file that stays locked while the app lives. A folder whose lock is free is a crash. Start offers *all* of them with name, time and picture,
  and the undo history comes back too. The recovered scene opens as unsaved changes of the original. Closed sessions stay 7 days under *File > Older Versions*, beside the kept saves.
- A full disk or a lost drive: said at once, tried again, and work goes on.
- **A simulation runs in a process of its own** and writes each frame into the packs when it is done, and at least every 10 seconds how to go on. After a crash of either side it goes on from the last whole frame. A changed setting gives other keys, so
  no wrong frame can be shown.
- **A lost card** (driver reset): everything on it is made again on a new `Card`. The window goes on, scene and jobs notice nothing. After three losses in a minute it stops trying, saves the session, and says so.

### Scripts and AI

- The commands stay the one way in. New: **big data** (a result's columns) reaches Python as shared memory it can read, and goes back through a command. **Limits** on memory, time, output and number of calls, which the person can raise.
- **Scripts that an AI writes** run in Monty, a Python written in Rust that has no way to files, network or programs. The old app uses it already. It runs in a process of its own with limits and gets the same `app`. The person's own scripts stay in
  full Python. To try first: that `app.move(...)` works in it and that it runs on Windows. If not: our Python in a Windows app container.
- **Outside AI** connects by MCP to a small program, `orrastra-mcp`, that ships beside the app. It speaks MCP on one side (the `rmcp` crate, pinned; both the 2026-07-28 protocol and the one before) and our own pipe on the other. The pipe is open to this user of this
  PC only. There is no network port, because any web page could try one.
- It has five tools: search commands and node types, read the scene, run a script, look at the result, take back. A script is one undo step. *Take back* only undoes the AI's own last step: when the person did something since, it says so.
- Off until the person turns it on. While it is on the window shows it, and lists what the AI did, step by step, each with *undo* and *show*. It can't open, save or delete files.

### When a result is "the same"

Settles the open point in DECISIONS.md for data and nodes.

- Counts, order, kinds, names, text, whole numbers, on and off: equal.
- Numbers: within 0.00001 of the biggest value in their column. The old answers hold 7 digits and the old app mostly worked in 32 bits.
- Shapes: the surface within 0.01 mm, or 0.00001 of the size where that is more; inside is inside. Far from the surface a distance is a guide, and only its sign counts.
- Randomness: old nodes draw from NumPy's generators, whose method is published and fixed. We write the few we need ourselves (seed sequence, PCG64, and its uniform, whole, normal and shuffled numbers) and check them
  against NumPy's, because a scatter with other points is another picture. Finished towns and landscapes are still pinned, as the plan says.
- A difference on purpose, or a bug of the old app we don't copy, goes in one list with its reason. A test reads it, the reviewer checks it, the owner judges it when it can be seen.

## Checklists

**Small things are part of done.** The old app missed many little things, such as setting origins, that make a 3D tool sturdy. Every piece names its checklists. Its pull request goes through
them line by line: *works*, *not needed because*, or *comes with piece or stage X*. A reviewer tries five lines at random, and an empty answer blocks.

The lists are in the project's shared files, `orrastra/tool-details/`, one for each area, each line with an id, where it comes from, whether the old app had it, and its stage. Which piece takes which list: see below, once they are written.

## The pieces

One pull request each. **One writer for each part of the code**; otherwise as many side by side as the table allows. A file outside one's own part gets only the lines that connect it.

| | Piece | Own part | Needs |
| --- | --- | --- | --- |
| 1 | Objects | `scene`, `core/commands/`, `core/edit.rs`, `window/side.rs` | |
| 2 | Results | new `jobs`, `store`, `geometry`, `nodes`; `view/parts.rs` | |
| 3 | Lost card | `gpu`, `view/viewer.rs`, `app` | |
| 4 | More old answers | `tests/old-app` | |
| 5 | Memory and disk | `store` | 2 |
| 6 | Scene files | `scene` files and steps, `commands/files.rs` | 1, 2 |
| 7 | Never lose work | `core/journal.rs`, `core/desk.rs`, start of the window | 1, 2 |
| 8 | Values, expressions, keys | `nodes/values`, `nodes/channels`, new `window/time.rs` | 2 |
| 9 | Points, curves, copies | `nodes/points`, `geometry` | 2 |
| 10 | Shapes | `nodes/shapes`, `field` | 1, 2 |
| 11 | Node editor | `nodes/zones`, `commands/nodes.rs`, `window/nodes.rs` | 1, 2 |
| 12 | Scripts and AI | `core/python.rs`, new `mcp` | 1 |
| 13 | Simulations | new `core/worker.rs`, zones of simulations | 5, 7, 8, 9, 11 |
| 14 | Huge scenes | `view`, `gpu`, linked scenes | 3, 5, 6, 9, 10 |

**Order.** First 1 to 4, side by side. When 1 and 2 are in, 5 to 12, side by side. Then 13 and 14. Then the clean-up pass, and the owner tries the build. 1 and 2 are the shared interfaces: they get the core design review by Fable before anything is
built on them, and 1 merges before 2.

**Reviews.** Second review by Fable for 1, 2, 3, 5, 6, 7, 13, 14, and for the sandbox and pipe of 12.

**Tests.** All checks on GitHub stay under 10 minutes together. Node answers are data run by one test for each family, so a hundred node types are one quick test. A piece that adds more than 30 seconds to a job makes something else quicker or splits the job. Long runs (a
scene bigger than a real PC's memory, a hundred kills) are a program run by hand at milestones; the short form of each runs on every pull request.

### 1. Objects

*A person can* move, turn and scale any object about its origin, set the origin, apply, clear and lock, parent and unparent keeping the place, group, hide, pick in order with an active one, type numbers with units and sums, and change the last thing done or do it
again, in the view, the sidebar and scripts.

Object records and picks as above; the step from old chains to places; `commands.rs` split into one file for each area, so later pieces don't meet in it.

*Passes if* every old scene shows every object where the old app has it, within 0.01 mm, at frames 0 and 24; Set Origin, Apply, parent and unparent move nothing on screen, also with turned, stretched and mirrored parents and children; each is one undo step; 50,000 objects keep every command under 1 ms and
long ones under 50 ms.

### 2. Results

*A person can* open a scene and see shapes appear together from all cores, change one and see only that one worked out again, and read on a node why it failed.

The four crates in their small form: jobs moved out of `core` with sharing of work; blocks and packs written and read, no limits yet; geometry columns and formulas; the engine with keys, wants, errors and stopping. The view draws results, and its own walk through nodes goes. One node of each
sort is built in full, as the pattern for the families: a value, a row by row and a whole geometry node, the shapes the view draws today.

*Passes if* the picture is the same as before; results are the same bytes with 1 thread and with 16; one change in the hall works out only what hangs on it; stopping takes under 50 ms; the speed trial is no worse.

### 3. Lost card

*A person can* go on working when the graphics driver resets.

*Passes if* a card made to fail in the middle of drawing, sorting shapes, resizing and opening is replaced each time without closing the window, with the same picture after it, and Vulkan's checker is silent. On a real card once, with Windows' own driver reset (Win+Ctrl+Shift+B).

### 4. More old answers

What the old app gives beyond default settings, for the 194 types: every choice of every setting, two values of each number, frames 0, 1 and 24, real things wired in, wrong ones too. A table of expressions and Point Code with their answers, errors included. Key curves of every kind at fractions of frames. Random
numbers. Object places with parents, origins and constraints. A scene with bricks, one with references, one with a node asset. And the list of all 524 types and 749 commands with the stage that brings each.

*Passes if* two runs with different hash seeds agree, everything is made by script with nothing private in it, and it adds less than 10 MB to the repo.

### 5. Memory and disk

*A person can* close a heavy scene and open it again without waiting for it to be worked out again, set how much memory and disk Orrastra uses, see what it uses now, and clear it.

*Passes if* with a budget of 256 MB, 2 GB of results are made, read back in random order and stay right while the whole process stays under the budget plus 300 MB; a pack cut off at any byte loses only its last block; a changed byte is noticed and worked out again; two Orrastras share the cache; a
full disk is said in words and nothing else happens. The owner's bay is measured on the owner's PC.

### 6. Scene files

*A person can* open old scenes and save them as new ones with the old file untouched, find missing files, open an older version, bring objects in from another scene, and send a scene as one file.

*Passes if* all old scenes open with the same data and go through save and open unchanged, unknown parts included; a scene with 1 GB of data saves a small change in under a second; stopping the program at every step of a save leaves the old or the new scene whole; a file moved with
its folder still finds everything; a scene of a newer Orrastra is never saved over.

### 7. Never lose work

*A person can* pull the plug and find the work again, undo history included.

*Passes if* a program that edits, drags, runs scripts, opens, saves and undoes is killed at 30 random moments, and each time what comes back equals the scene at most one second before; the same with the real `orrastra.exe` on Windows; an entry that breaks on the way back is left out with a word, and the rest
is there; two crashed sessions are both offered; the scene's thread is no slower than before.

### 8. Values, expressions, keys

*A person can* use every value and text node, type an expression into any number, set a key, and move through time.

98 types; the one evaluator for old expressions, Point Code and the Expression node (Python's grammar and number rules); key curves with their modifiers, on nodes and objects; the frame, play and a simple time bar. The full key editor is stage 5.

*Passes if* all answers are the same (rule above); no text typed or read from a file can hang or crash it; a formula over 10 million points beats the old app on the same PC.

### 9. Points, curves, copies

*A person can* build and scatter with these 45 nodes and see points, curves, meshes and a million copies in the view.

*Passes if* all answers are the same, scatters point by point; row by row nodes do 200 million points in a budget of 512 MB; every one beats the old app's time.

### 10. Shapes

*A person can* use the 44 shape, curve and surface nodes, and pick and measure what they make.

`field` grows from a list of solids to a full recipe (bend, repeat, mirror, shell, joins of joins), exact where it can be. The card draws what stage 1 draws; the rest shows through a simple mesh of its surface until stage 3 draws recipes in full.

*Passes if* all answers are the same; moving, turning and mirroring keep it exact; the distance never says more than the true one, so no ray can jump through a wall; the cutting test keeps its speed.

### 11. Node editor

*A person can* add, wire, cut, insert, swap, mute, group, frame, note, copy and paste nodes, make a group into an asset of their own and open it, run part of a graph for each piece or many times, and look at what any wire carries.

*Passes if* zones, assets and groups give the old answers; pasted nodes keep their expressions and wires between them; 50,000 nodes still pan at the screen's pace at 4K; each is one undo step.

### 12. Scripts and AI

*A person can* let an AI help on the open scene, see each thing it did, and take any of it back, or turn it off and lose nothing else.

*Passes if* a script reads 10 million points in under 0.1 s; endless loops, 100 GB of memory and a flood of output or calls end with a plain message and the window keeps its pace; a set of tries to reach files, network, programs and other users' pipes all fail; two AI programs of both protocols connect; an AI's *take back* never
undoes the person's step.

### 13. Simulations

*A person can* play a simulation while working on, stop it, go on after a crash, and bake it.

Simulation zones in the worker process, with frames in the packs; the same way in for the solvers of stage 5. Played with moving points; no real solver yet.

*Passes if* killing the worker or the app at 10 random moments loses at most 10 seconds, and the frames after it are the same bytes as without the kill; a changed setting never shows an old frame; the window keeps its pace while it runs.

### 14. Huge scenes

*A person can* fly through, change and save a scene bigger than the PC's memory.

Levels, loading by camera, budget of the card, linked scenes, and a generated town of any size to try it with (*File > Town*). It is drawn plainly; the picture engine is stage 3.

*Passes if* with 512 MB of memory and 256 MB on the card, a town of 4 GB opens to a first picture in under 2 s, moves without a gap over 0.1 s, takes an edit and saves it, and never passes the budget plus 300 MB; the picture at rest is the same as without a budget. On the owner's PC, with leave, the same with a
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
