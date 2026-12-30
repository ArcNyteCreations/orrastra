# How Orrastra is put together

The core design of stage 1, for review before much stands on it. The plan's section 3 says what it is for; this says how. What is
settled in code is in [DECISIONS.md](DECISIONS.md).

## The parts

| Crate | What | Knows nothing of |
| --- | --- | --- |
| `slang` | Build scripts turn Slang files into programs for the card | everything else |
| `gpu` | The card: memory, programs, turns of work, a window's inside, a thread that draws | scenes, toolkits |
| `scene` | A scene, its versions, old files in and out, what each node type is | the card, windows, threads |
| `core` | The one list of commands, undo, jobs, Python, what the panels read | the card, toolkits |
| `view` | The 3D view: draws shapes into an image | toolkits |
| `ui`, `app` | Our own toolkit, and the window made with it | |
| later: `app-qt` | The same window with Qt Quick | `ui` |

Both windows stand on the first five and get the same data from them. Nothing in those may be there for one toolkit only.

## Threads

| Thread | Does | Never |
| --- | --- | --- |
| Window | Takes input, lays out what is visible, hands over a list of things to draw | Files, waiting, work that grows with the scene |
| Draw | Owns the screen; draws the newest list. The only one that waits for the card and the screen | |
| Scene | Runs commands one after another, each in well under a millisecond, and publishes the new version | Files, long work |
| Workers, one a core | Jobs: opening, saving, working out nodes, what panels read | Changing the scene |
| Python | A process of its own (below) | |

**One way in, one way out.** Whoever wants a change sends a command to the scene thread. Whoever wants to know reads the newest
`State`, a pointer swapped whole. No lock is held longer than it takes to copy a pointer, so nobody can hold up the window.

## The scene

- A `Scene` never changes. An edit makes a new one that shares everything untouched, so a version costs what the edit touched. Nodes
  and wires sit in shared sorted maps; a node is `Arc`ed and has its type, settings, place in the file, and *whatever else the file said
  about it*.
- **Nothing in a file is lost:** what we don't know, at any level, is kept as it was read and written back. Numbers keep their exact
  text. The test: open each old scene, save it, and get the same bytes.
- `State` = the scene, what is picked, the frame, and which version is on disk. **Undo** is a list of states with names. A drag is one step:
  its commands carry the same gesture number, and each replaces the last.
- Settings that hold big text in old files (strokes, parts) stay as shared text; nothing copies them. Their own store comes in stage 2.

## Nodes

- One description a type: name, group, inputs, outputs, and settings with unit, limits, usual range, step, choices, help and default. The
  settings panel, search, Python, AI and checks read it. The 524 old types come from the table exported in stage 0; a type
  that Rust can work out adds a function. One it can't yet is shown with all its settings and marked "not here yet".
- **Working out:** a result's key is a hash of the type, the settings and the keys of what is wired in. A new version is compared with the
  last by pointers, only new keys are worked out, on all cores, and an old result stays in view until the new one is there. Results have a memory budget.

## Commands: the one list of tools

- A command has a name, search words, one line of help, keys, where it applies, its place in the menus, inputs (described like node
  settings), a check that says **why not** in words, and a function from `State` to `State` or to a job.
- Menus, search, keys, the tool column, right-click, Python and AI are all made from that list. There is nothing else to add a tool
  to, and no way to make one that can't be reached. A test fails for a command with no place on screen.
- "Where am I" is one value, the workspace. It decides the tool column and the open panels.
- Old command names stay where they fit, so old scripts mostly read the same.

## Jobs

A name, progress, a stop flag and a key. Starting one with a key that is running stops the older one, which is how an edit cancels work it made
pointless. A job never changes the scene: it hands its result to the scene thread as a command. The window lists what runs
longer than a moment, with a stop button. Files are written beside their place, then swapped in.

## What panels read

Anything that grows with the scene (the object list, node positions and wires, search entries) is worked out by a job for each version
and published like the state. The window touches only rows and cards it shows.

## Python: a process of its own

The plan says "inside the app on its own thread, can be stopped at any time". The second half is not possible inside: a script stuck in a C library, or one
that catches every error, can't be stopped without taking the app along, and a crash in NumPy or an AI library would be ours. So Python
runs as a child process, plain CPython shipped beside the app, that talks to the scene thread over a pipe and sees the scene only
through commands and questions. *Stop* asks first and ends the process after a second. What it costs is some tens of microseconds a
call. A whole script is one undo step. This also makes the later sandbox for AI-written scripts possible.

## Drawing

- Every program on the card has the same layout: 128 bytes told, buffers by address, images by number. Dropping something the
  card still uses is safe: it goes when the work begun before that is done.
- Everything is drawn into an image. The window only shows it, tests read it, and Qt can be given it.
- Our own toolkit draws rectangles, glyphs, icons and wires with one program, from one list. The node editor's cards stay on the card in their own
  coordinates; moving or zooming changes one matrix, whatever the number of nodes.

## Measuring both windows the same way

A thread asks the window's thread for a sign of life every 5 ms, through the toolkit's own way to wake it. The longest time without an answer is the
longest stop. It needs nothing from the toolkit, so both windows get the same clock.

## Not in this stage

Autosave, recovery, a lost card, loading in chunks, sandboxing, AI connection: stage 2. The design leaves room: states are complete
and cheap to hand to a saving job, and results are found by key, so they can live on disk.

## Asked of the reviewer

1. Python as a process instead of a thread.
2. One scene thread for all commands. It is simple and gives one order of events; it holds as long as no command is slow. Is a hard limit on their time needed?
3. Unknown parts of a file kept beside the known ones, instead of the whole file as read plus changes.
