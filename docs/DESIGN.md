# How Orrastra is put together

The core design of stage 1. The plan's section 3 says what it is for; this says how. What is settled in code is in [DECISIONS.md](DECISIONS.md).

## The parts

| Crate | What | Knows nothing of |
| --- | --- | --- |
| `slang` | Build scripts turn Slang files into programs for the card | everything else |
| `gpu` | The card: memory, programs, turns of work | scenes, toolkits |
| `scene` | A scene, its versions, old files in and out, what each node type is | the card, windows, threads |
| `core` | The one list of commands, tools that are dragged, undo, jobs, Python, what the panels read | the card, toolkits |
| `view` | The 3D view: draws shapes into an image | toolkits |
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
| Scene | Decides the order of changes and publishes the new version | Files, long work |
| Workers, one a core | Jobs: opening, saving, long commands, scripts' changes, working out nodes, what panels read, making programs, freeing old versions | Changing the published scene |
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
- **A file from a newer Orrastra** opens with what we know, says so, and is not saved over without asking.
- **Saving** writes beside the file, forces it to the disk, then swaps it in, and keeps the one before as `.orrastra1`, as the old app does.
- `State` = the scene, what is picked, and which version is on disk. **Undo** is a list of states with names, so it brings back what was picked too. The
  frame, the camera and the open panels belong to the sitting, not to the state: playing makes no versions, and undo leaves them alone.
  Undo ends where a scene was opened. It keeps 1,000 steps or 1 GB, whichever comes first, and says when it forgets.
- A drag is one step: its commands carry the same gesture number, and each replaces the last. What changes nothing is no step and keeps redo, and so does a drag that was given up.
- A step keeps its command and inputs, so *Adjust Last Operation* can run it over with other numbers, and *Repeat Last* do it again. It knows whether a person or a script made it.
- Settings that hold big text in old files (strokes, parts) stay as shared text with their hash beside them; nothing copies them. Their own store comes in stage 2.

## Objects

An object is a record of its own (`scene::Object`): the node that makes its shape, its place, its origin, its parent, locks, collections, and where it is seen. Several objects
can show one node, each with its own place and origin.

- **The place formula is written once,** in `scene/places.rs`. A point `p` of the shape stands at `parent * kept * (location + slant * rotation * scale * axes⁻¹ * (p - origin))`, with the
  delta added to the location and coming over rotation and scale. `kept` is the parent's inverse from the moment of parenting. `slant` holds what a rotation and a scale can't, such as what is left after unparenting from an unevenly scaled parent; nearly always there is none. It sits
  inside the location, so the location is always where the origin stands. Numbers are 64-bit, in meters and degrees, and stay as they were typed, also past 360 degrees and in the rotation's own mode.
- **An origin is set once and stays.** Set Origin changes origin and location (and, for turned axes, the rotation), never the shape, and only this object. What changes a parent's origin works the children's `kept` out anew. Nothing moves on screen.
- **Apply** takes rotation and scale into the shape: into the numbers of a plain solid, or as a step for a turn with an even scale. What it can't take in yet it refuses, and says why; with several objects it does all or none. On a shape that others show too it refuses unless
  *Own Copy* is on. Cut, Join and Geometry to Origin change a shared shape for all who show it, and say how many.
- **Everything has an id, and its name is a label.** Ids of objects, nodes and collections never change, and everything points at ids. In an old file the old name is the id, so what we don't understand still points right after a rename. A new id is 128 bits of chance as `~` and 26 letters, which no old name can be. It is drawn
  before the command and handed to it as the input `new`; the ids of whatever else the command makes follow from it. So a command that is written down makes the same ids again. People and scripts may give a label wherever an object is asked for. Labels are unique, `Cube.001`.
- **An old "place" step becomes the object's place** (`scene/steps/old_app.rs`) only when nothing but this object uses it, it is the last step, its pivot has no keys, and no expression names it. Otherwise it stays a step of the shape. What else the file said about it stays with the object, under `from`. The origin of an old
  object is what the old app took: the middle of its box, worked out once and written down.
- **Where a scale is zero** the object isn't seen or hit, nothing divides by it, and Apply and parenting to it are refused. A negative one mirrors.
- **The view draws a shape once and places it by a matrix.** Rays go through the shape's own space, so uneven and negative scales need nothing special. An object without a shape is an empty: a few lines over the picture.
- **What is picked** is a list of objects in the order they were picked, and the active one, which other tools go by. The nodes picked in the node editor are a list of their own. Picking is no undo step and has a short history of its own; undo puts back what was picked when the change was made.

## Nodes

- One description a type: name, group, inputs, outputs, and settings with unit, limits, usual range, step, choices, help and default. The
  settings panel, search, Python, AI and checks read it. The 524 old types come from the table exported in stage 0; a type
  that Rust can work out adds a function. One it can't yet is shown with all its settings and marked "not here yet".
- **A result's key holds everything the result depends on**, in 128 bits or more (BLAKE3): the type, *the version of the code that works it out*,
  the settings, the keys of what is wired in, and whatever else the type declares it reads: the frame, a file (by its content, not its path), the camera or other parts of
  the scene. A type can only read what it declared: its function is given nothing else.
- So a correction to a node makes its old results old, on disk too, and "looks exactly the same" for a finished town means keeping
  results with their keys pinned.
- **Working out:** a new version is compared with the last by pointers, only new keys are worked out, on all cores, and an old result stays in view until
  the new one is there. Results have a memory budget.
- Expressions and formulas in old scenes are written in Python's grammar with Python's number rules. They get a small evaluator in Rust that gives the
  same numbers. Opening a scene never needs Python.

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
- **Tools that are dragged** (moving, turning, the cutter) are in `core` too. A tool is a plain value: it takes the input described above, holds what the drag has so far, and gives
  a command with the drag's gesture number. The window, scripts and tests drive the very same tool.
- "Where am I" is one value, the workspace. It decides the tool column and the open panels.
- Old command names stay where they fit, so old scripts mostly read the same.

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

## Jobs

A name, a stop flag and a key. Progress comes with the first job that can tell how far it is. Starting one with a key that is running stops the older one, which is how an edit cancels work it made
pointless. A job never changes the scene: it hands its result to the scene thread. The window lists what runs
longer than a moment, with a stop button.

## What panels read

Anything that grows with the scene (the object list, node positions and wires, search entries) is worked out by a job and published like the state.
It goes over the whole scene, which keeps up with a drag at 50,000 nodes, and keeps the cards that did not change. The window touches only rows and cards it shows.

## Python: processes of its own

The plan says "inside the app on its own thread, can be stopped at any time". The second half is not possible inside: a script stuck in a C library, or one
that catches every error, can't be stopped without taking the app along, and a crash in NumPy or an AI library would be ours. So Python
runs as a child process, plain CPython shipped beside the app, that sees the scene only through commands and questions over a pipe.

- *Stop* asks first and ends the process after a second, with every program the script started. They also go when Orrastra crashes: on Windows
  through a job object, elsewhere because the process sees its pipe close.
- **A script works on one version.** What it reads doesn't shift under it, its commands build on that version, and the
  whole script is put in as one swap and one undo step.
- **Questions take many things at once**, so a script that looks at every node asks once, not 5,032 times. One call takes about 70 microseconds.
- **Big data** (points, fields, pictures) goes through shared memory, not the pipe. Comes with the first node that has some.
- One process for each add-on and for AI-written scripts later, so none can take down another.

## Drawing

- Every program on the card has the same layout: 128 bytes told, buffers by address, images by number. Dropping something the
  card still uses is safe: it goes when the work begun before that is done.
- **Work for the card comes in slices.** The card does what it is given in order and can't be interrupted, so half a second of work for a cut or a node would freeze the
  picture though no thread waits. No single `send` may take longer than 4 ms on the reference card, whoever sends it; `Work::part` measures it, and long work gives way when the painter waits. Until the build has a real card, the
  measuring run on the owner's PC checks this.
- **Programs are made by jobs, never while drawing,** and kept in a cache on disk. Until one is ready the view shows a simpler picture.
- **The card holds nothing that can't be made again** from the scene and from results on disk. So everything made with it belongs to
  the painter, made by one function that is given a card, and nobody else keeps a hold of the `Card`.
- **A lost card** (its driver was reset or updated, or it was unplugged) is noticed at the next picture, or within a second when nothing is drawn. So is one that finishes nothing for a minute, whatever its driver says. The painter drops all of it, waits up to 5 minutes for
  a card (a driver update takes a while), at first only for the same one, and draws the newest picture there. No wait on the driver is without a limit: one that takes over 10 seconds to let go of a card or to open one is left behind on a thread of its own. When the drawing itself is stuck in a call of the driver for a minute, no other card can have the window, so Orrastra closes as after three losses. Time the PC or the program slept does not count. Meanwhile the window keeps its last picture and its title says what it waits for; scene, jobs and scripts notice nothing. After
  three losses in a minute, each after a picture was shown, it gives up: Orrastra closes, puts a scene that is not saved in a file beside the person's own, and says where. `ORRASTRA_LOSE_CARD="5 1"` loses the first card after 5 seconds and the next one
  after 1, to try it out; nothing happens to the driver or to other programs.
- Everything is drawn into an image. The window only shows it, tests read it.
- Our own toolkit draws rectangles, glyphs, icons and wires with one program, from one list. The node editor's node cards stay on the graphics card in their own
  coordinates; moving or zooming changes one matrix, whatever the number of nodes.

## Measuring the window

Three clocks, because a window whose thread always answers can still stand still:

1. **Longest stop.** A thread asks the window's thread for a sign of life every 5 ms, through the toolkit's own way to wake it.
2. **Longest gap between two pictures** reaching the screen while something changes. Counted when the card has finished one.
3. **From an input to the first picture that shows it.** A picture knows when the first input it answers came in.

What they do not say: the third ends with the first picture made after the input. The panels and the 3D view follow a changed scene a moment later, so
there the hand can be ahead of what it changes. And a finished picture still waits for the screen's next refresh.

**One picture at a time.** The next one is begun when the last is on the screen (`VK_KHR_present_wait`), so it shows the newest input and never stands in a line. A picture
that takes the card longer than a refresh is followed as soon as the card is done, and so is every picture where the driver can't tell.

`core::Clocks` has all three. `core::Trial` says what the hand does, for how long, and writes the table; the window plays it through the way real input comes
in (*Window > Speed Trial*, `orrastra --trial`, or `orrastra --trial FILE` with a scene of one's own). Same scene (*File > Storage Hall*), same size, and judged by the plan's pass list: nothing above 0.1 s while the bay opens, all 5,032 nodes panning at 60 pictures a second.

## Not in this stage

Autosave and the journal, recovery, loading in chunks, sandboxing, AI connection: stage 2. How they are built, and what they change in the
above (the journal holds changes and not commands), is in [STAGE2.md](STAGE2.md).
