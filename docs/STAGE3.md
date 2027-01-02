# Stage 3, the picture engine: design and split

What stage 3 builds, how, in which pieces, and how we know each is done. [DESIGN.md](DESIGN.md) says how things are now. A piece that is
finished moves its part of this file there, shortened to what is true, and takes it out here. When the stage is over this file goes.

Nothing of this is built yet. Building starts when the foundation's last pieces and its clean-up pass are merged; piece 0 does not wait for that.

The stage passes when (the plan, section 7, and what the owner said since):

1. the owner can't tell a shortcut from the full version, in blind pairs
2. finals beat the old app's time at equal grain on the same PC (piece 28 says on which scenes and who measures)
3. in a heavy render the card is kept busy, and the performance log shows it, from the first test build on
4. forests, jungles and open valleys are test scenes beside the hall and the town, and everything holds at 3840 x 2160

**How point 1 is judged while nobody tries the build.** The owner wants to try the program after stage 4 (December 31, 2026). So looks are judged from samples shown in chat, and work goes on meanwhile.
A shortcut that only the owner's eye can pass is built and measured, and **stays switched off in finals until the owner has answered**; the view may use it, marked. No piece waits for an answer: it passes on its numbers with the samples sent, and piece 28 asks for the answers together. One shortcut can't be switched off, the far average in scenes beyond memory, and there a number stands in (*Huge scenes*). *Samples for the owner*, below, lists them.

**Where it comes from.** The research is in the project's shared files, `orrastra/picture-engine/`: five findings files, five checklists and `00-START-HERE.md`. Where that page and this file differ, this file is asked first and the
answer goes into both. Speeds named here are goals to measure against, taken from the research; none is a promise.

**Three words, as this file uses them.** A *piece* is one pull request of this stage, and nothing else. A *work* is one batch of steps sent whole to the card (`gpu::Work`, [WORDS.md](WORDS.md)). A *pass* is only Blender's render pass, what a compositor gets; a run of work is called a run.

## The choices

### One engine, one path

- **There is one way to work out a picture.** One path loop, one way to read a material, one list of what gives light, one set of limits. The 3D view and a final differ only in a named list, the *quality block*: how many paths, the noise limit, the time limit, borrowed light, noise removal, how many pixels. A new setting that differs between the two is a new line in that list, or it is one value for both.
- **A view at rest is a final.** When camera and scene stop changing, the view drops everything borrowed and adds up the same samples a final would. Left alone it becomes the final of that frame, and a test compares the two.
- **Solid, clay and the like are the same engine** with a plain material and a studio light, and paths of one step. Their quality block works out every pixel while the view moves, because a path of one step can afford it and a cut has to stay crisp in the drag. So there is no second drawing code to keep equal, and each part of what stage 2 drew with goes in the last piece that needs it (*What changes in the foundation*, below).
- **Every final runs in a process of its own, a still too,** as the plan says (section 3): the same program started with a word, the way pull request 59 starts simulations (`core/worker.rs`), without a window. It keeps the scene as it was when the render was asked, so editing goes on in the window meanwhile. It outlives the window, goes on after a crash, and is found again at the next start. The first form of this file let a still carry on the view's own picture; that had no answer for an edit or a crash in the middle. What it gave is kept another way: the view at rest already is the final of its frame at the view's size, and *Save the View's Picture* writes it, named as that. Goal for a still: first pixels 2 s after *Render Image* on the hall, measured in piece 23.
- **The window and a final share the card.** Each has its share of both budgets. While a final runs, the view shows less detail and the render window says so; pausing the view gives the final all of it. A driver gives no promise on how two programs take turns, so the render sends short works and rests when the window tells it a hand is moving (test 5).
- **A frame whose simulation is not there yet is waited for.** The render asks for it as someone who waits (pull request 59), says so in the render window and the log, and never renders a result that is still coming.
- **Never a picture that was not worked out:** no frames invented in between.

### Work for the card: a program for each bounce, short works

The old app's one big program used a fifth of the card (8 to 11 of 32 lanes busy, measured there). Its staged try did no better because a path carried 1.7 KB and the one huge shading program stayed. Both causes are designed out here.

- **Paths wait in a queue between bounces, and for now one program does a whole bounce:** find the next box and step the recipe, shade, and ask the shadow ray inside the same program, so the worst a bounce can cost is two walks. In test 3's stand-ins one program for the whole path was still quicker by 10 to 24 % (*What the tests said*, below), and this way was taken for what holds without a measure: a path can stop between two bounces, for a swatch, for long work and for what is learned at fixed sample counts, and the worst one work can cost is one bounce and not all of them. **In the real engine it is the quickest too** (piece 1, RTX 4090, 3840 x 2160, each way twice): 75 million paths a second in the open hall and 15.9 in the closed one, against 69 and 14.3 with two bounces a work, 64 and 12.7 with four, 50 and 9.7 with the whole path. The words *stage* and *queue* below mean the bounce and these few: make paths; a bounce; fill missing swatches; long work; add to the picture. **Test 7 can still cut the bounce in two:** test 3's materials were stand-ins, and uneven, costly shading is what separate programs are good at. So finding and shading are two parts of the bounce with only the path's hit columns between them, and cutting the bounce in two is no rebuild. The record of a waiting shadow ray stays as counted below: for a shadow ray whose march runs out, and for pieces 8 and 9, which ask several lamps at one hit.
- **Work of uneven length gets its own queue,** and only that: a march that ran out, a walk under a surface, a stretch of smoke, a missing swatch. A material that costs much more than the others gets a queue only if test 7 shows that it pays. Our own test on the card: a lamp proof was 1.7 times quicker inside one program and 2.4 to 6.9 times with the unsure pixels in a run of their own. Long marches, walks and missing swatches are such work.
- **A path is small:** columns, packed, 112 bytes as counted below and never over 200. Every column is there by name, used or not, so that the pieces after piece 1 fill columns and never change the format. A piece that needs more says why in its pull request.
- **Every loop has an end, and what it leaves always gets further.** A march, a walk under a surface and a stretch of smoke keep how far they got, and go on from there in the next work. The walk through the card's ray hardware can't be kept: its state ends with the program's run, and it hands us boxes in no order. This file first had three rules for going on with it anyway (a hit for now, the ray cut in half, boxes by their ids); they cost 24 to 39 % of the rays in the tests. Piece 1 has a simpler way with exact hits: **every ray takes the hardware's plain walk first, and one whose march ran out or that met too many boxes begins anew in our own walk,** in the queue for long work, where it can stop anywhere and always gets further (DESIGN.md, *The picture engine*). At 4K about 4 rays in a million need that in the open hall and 107 in the closed one, and no ray is given up. **A ray that creeps along a surface is never taken as touching it in a final or in the view at rest:** that would draw another shape, the same wrong pixels in every sample along every edge seen at a flat angle. Only the moving view may do that (piece 4), from a ray's fourth go on and never wider than 8 times the ray's own width there, marked like its other borrowed things.
- **Short works, and the card never empty.** The size of a work comes from **what it really costs, counted on the card while it runs:** every step of every ray counts, and once a work has cost its share, the paths left wait for the next one. The share comes from what the card got through lately, with a fixed ceiling, and is small for the first work of a new scene. (The first form of this line sized works by a worst case measured once for each card; counting needs no such run and is right for each scene.) **No work grows by more than four times the last one measured:** a test program without that cap doubled its strips after a cheap one, held the 4080 for 2.8 s and made two driver errors. The render keeps the next works waiting on the card, so the card always has something and the painter still gets in between. How many paths wait in each queue stays on the card: whoever sends the next work never reads a count back first, sizes are capped there, and the log reads counts a few pictures late. Where the card offers a second queue the render may use it, but no driver promises that two queues run side by side, so everything must hold with one (test 5). **A card that has rested is slow at first:** the 4090 ran at 210 MHz in the first second of a test and at 2700 after it, 13 times slower, so a work sized for 4 ms would hold it for 50 ms just when a hand first moves. After a pause works start small and grow with the times measured.
- **Rays are asked from compute programs** (ray queries). Reordering by the driver is at most an extra on cards that do it; nothing needs it.
- **Programs are fixed.** No scene makes a program: materials, formulas and recipes are data that fixed programs read. So a new scene or material never waits for a compile. It costs nothing that can be measured (test 7), so no program is ever made for a material.
- **A render done twice is the same picture, bit for bit, on the same card, driver and build.** Fitting lamps to a photo (stage 4) needs that. Between two makers' cards it is the same picture within grain, no more: they round differently, and one flipped choice gives a path another sample. Four rules keep the first half true, for finals and for the view at rest (the moving view is free):
  - random numbers come from the pixel, the sample and the seed (Owen-scrambled Sobol by hashing, blue noise across pixels for the first samples), never from a counter that depends on order;
  - **sums are whole numbers with a fixed point,** added with the card's own atomic adds, so the order in which samples arrive changes nothing. A sample's light is rounded to a whole number up or down by one of the path's own random numbers, so that rounding leans nowhere and still repeats. Piece 1 checks on the software driver that 64-bit atomic adds are there, and builds them from 32-bit ones with a carry where they are not;
  - what the engine learns as it goes (which lamps arrived, saved light, where a tile stands) is read only as it was at fixed sample counts: 16, 32, 64 and so on. At such a count the paths below it are finished before a path above it is made. That empties the queues a few times in a render, and the log names it;
  - nothing in a final depends on what happened to be loaded or stored: a path waits for its swatch and for missing detail (below), and which hits are checked comes from their key.
- **The engine has a thread of its own** that feeds the card and owns the engine's things there, as the painter owns the window's. DESIGN.md says today that everything on the card belongs to the painter; piece 1 changes that line and writes down who may send when (one lock around a send, handed out by `gpu::Turns`, or the second queue), how a finished picture reaches the painter without anyone waiting (the engine draws into images of its own and the painter takes the newest that is done), and the order at a lost card (the engine stops sending and lets go, the painter brings the new card, the engine makes its things again from the scene and the disk).
- **A final's sums come down from the card and are saved beside the output,** without stopping the tracing. They are large (2 GB at 3840 x 2160, and 5.2 GB with 16 groups of lamps), and a drive wears with what is written to it, so saving is limited (the owner, December 31, 2026): **the first save after one minute, then at most one every 5 minutes, and never more than 24 GB in an hour.** The 5 minutes are a setting. Where a save is larger than 2 GB the time between saves stretches to keep that amount: with 16 groups of lamps to 13 minutes. A save takes two files in turn, so a crash in the middle of one leaves the other whole and **the disk never holds more than these two files**; into each go only the tiles that changed since that same file was last written, packed. A save that is still going is never joined by a second. Between saves the sums also come down into main memory, about every 10 seconds, which wears no drive. So a lost card costs seconds, and only a crash of the render itself or a power cut costs up to 5 minutes of a long render, or up to 13 with 16 groups of lamps. At most 24 GB an hour pass through the drive either way, less as tiles finish. The log says how much a render wrote. An animation's finished frames are files already; a frame shorter than 5 minutes is saved once, after its first minute, or not at all.

#### What a path, a shadow ray and a pixel hold

Counted so that piece 1 can fix the format once. *Needs it* names the first piece that fills the column.

| A path | Bytes | Needs it |
| --- | --- | --- |
| Pixel; sample, bounce and flags (a hit too coarse, a swatch missing, a hit for now) | 4 + 4 | 1, 7, 10 |
| Where the ray starts, in the card's 32 bits around the camera's point | 12 | 1 |
| Its way, as two numbers | 8 | 1 |
| From how far to how far it is asked | 8 | 1 |
| Its width and how fast that grows | 4 | 3, 7, 10 |
| Its time in the shutter; its wavelength, or none | 2 + 2 | 16, 13 |
| What the path still lets through, three numbers | 12 | 1 |
| The chance of the last bounce and the facing it left from | 4 + 4 | 8 |
| The hit: page, placed thing, box or triangle, the step that owns it | 4 + 4 + 4 + 4 | 1, 3, 10 |
| What it is inside: four materials with their ranks | 8 | 13 |
| Where long work stands: a march, the id reached among boxes, a walk under a surface, a stretch of smoke | 8 | 1, 14, 17 |
| Which of the five sums its light goes to; the link set of the surface it left | 2 + 2 | 19, 8 |
| The swatch it waits for; its record for learned directions | 4 + 4 | 7, 20 |
| **Together** | **108**, kept at 112 | |

| A waiting shadow ray | Bytes | Needs it |
| --- | --- | --- |
| Pixel; sample, which sum, flags | 4 + 4 | 1, 19 |
| Start, way, how far | 12 + 8 + 4 | 1 |
| The light it carries if nothing is in the way, three numbers | 12 | 1 |
| The lamp, its group and its link set | 4 + 2 + 2 | 8, 18 |
| Width, time, wavelength | 4 + 2 + 2 | 7, 16, 13 |
| Where long work stands | 8 | 1, 14 |
| **Together** | **68** | |

| A pixel | Bytes | Needs it |
| --- | --- | --- |
| Five sums (direct, bounced, through glass, under the surface, smoke), each with the sum of half its samples, three whole numbers of 64 bits | 240 | 1, 19 |
| Samples so far; hits that were too coarse | 4 + 2 | 1, 10 |
| Depth, facing, both albedos, roughness, motion, the shift inside the pixel | 4 + 4 + 8 + 2 + 4 + 2 | 1 |
| Ids of the placed thing and the material | 8 | 1 |
| **Together, without lamp groups** | **278** | |
| Each group of lamps, while the mixer or a final keeps it | 24 | 18 |

At 3840 x 2160 that is 2.3 GB for the pixels and 0.2 GB for each group of lamps. Piece 1 may pack the sums tighter if the bits stay the same; it may not make them numbers with a floating point.

**The card's memory, as each piece may count on it** (a 24 GB card, the view at 3840 x 2160): pixels 2.3 GB, 1.2 GB of it so far, as piece 1 fills two of the five sums; 16 groups of lamps 3.2 GB while the mixer is open, else none; memory of earlier pictures 0.3 GB; 1 million paths, their shadow rays and the queues 0.2 GB (4 million were no quicker); swatches up to test 4's limit, 3 GB; noise removal about 1 GB, not measured; other programs on the PC 1 to 2 GB. That leaves 11 to 15 GB for shapes, boxes, pictures and smoke, and a final beside an open view has about half of it.

### Keep the card busy

The owner, December 30, 2026: the old app in a render used "maybe 10% of the CPU and 20% of the GPU". So:

- **Every stage is a named part of a `gpu::Work`, and every other long step is a job,** so the performance log sees all of it from the first test build. The log gets what a render adds: paths and samples each second, lanes busy in each stage where the card can tell, how full each queue was, and what the render waited for.
- **A long idle stretch in a heavy render is a fault.** *Passes if*, for every piece that renders: in its test scenes the card has our work on it at least 90% of the time, by our own clocks, no second goes by below half without the log naming why, **and paths each second stay above a floor for that scene:** on the 4090 at 3840 x 2160, 52 million paths a second in the storage hall and 11 in the same hall with a roof on it, 0.7 of what piece 1 reached with one plain material (75 and 15.9, the card 99 to 100 % busy). A piece that makes a path dearer writes its own number here, and why. A render that sends small, half-empty works is busy and fails. The system's own load number only says that something ran.
- **Nothing waits for the card without need:** shapes are made ready on the card and never copied back (measured: copying back was 22.7 of 24.2 s); the next frame is made ready while this one is traced; saving, noise removal and reading back have their own line.
- **The processor's work is spread over all cores** where there is any: files, pictures, making shapes ready. A render whose only work is on the card leaves the processor idle, and the log says so.
- **Every speed trial on a PC** reports load of card and processor, memory on both, and what was waited for, each second, as stage 2's do.

### Shapes on the card

- **The recipe is drawn itself.** Space around a shape is cut into cells in two or three levels; each cell keeps the list of steps that matter there, of any length (the 128 steps of today go). Empty cells are not kept. A cell with a long list is cut again.
- **Made ready on the card, in slices, never copied back,** all shapes of a scene side by side. Until a shape is ready the picture shows the one before.
- **One box for each shape goes into the card's ray hardware,** and the shape's cells are walked inside it. Test 2 decided that: one box a shape gave 1370 to 1620 million rays a second, a box for each block of cells 900, for each cell 380. So an edit rebuilds nothing in the hardware unless the shape's box grows. A shape much larger than the tested ones (32 cells along its longest side) may still want more boxes; piece 3 measures where, and before it uses them finds why the rules for the walk were 30 to 50 times slower with blocks on thin leaves (35 million rays a second; not creeping rays, the cause is not known). Each ray has a limit of boxes and of steps in one work (*Every loop has an end*, above).
- **While a shape is dragged or cut it is one box whose cells are walked,** as the view does today: no structure is built inside a drag.
- **One way to ask what a ray meets, two bodies behind it:** the card's ray hardware, and our own tree of boxes walked in compute for cards without it. The code inside a box is the same in both, and both are tested on every change. **Where the camera's first hit comes from is a part that can be changed, from piece 1 on:** rays, or drawing the boxes where that is measured quicker (leaves, below). It has to be the same hit.
- **Numbers.** The scene is in 64 bits. On the card everything is 32 bits around a point near the camera that moves with it, and each shape is worked out in its own space. How far a ray starts off a surface, and when a march stops, come from the shape's size and the ray's width at that place, never from one fixed number.
- **The hit and its facing come from the same list of steps,** and at a crease from the step that owns the hit, never an average.
- **A formula or noise inside a shape** is a short list of instructions with bounds over a box (the design of Fidget, which is free), read by the same fixed programs.
- **What has no recipe** (scans, sculpting, results of simulations) is curved sheets that agree at the borders of their cells; where they miss the tolerance, that cell keeps distances. Meshes that are brought in stay triangles.
- **One form of an object in one picture.** Camera, shadow and mirror rays meet the same form, or a ray starts on one and lands above or below itself on the other. So the level of detail of a part of the world is picked once for a picture, as the finest that any camera ray, sharp mirror or shadow ray asked for (a shadow's edge on a near wall needs the far tree as fine as the edge is sharp), and every ray meets that. The ray's width picks only what changes no shape: the size of a swatch, the level of a picture, and what is asked to be loaded. A wide bounce ray so meets a form finer than it needs, which costs time and never a wrong shadow.

#### Which shape is drawn how

Every kind of shape, change and seam the scene has today (`field/src/shape.rs`). *Today* is what the card draws from the recipe in stage 2; everything else is drawn there as a mesh made in main memory. Until its piece is in, a kind keeps that mesh, and piece 26 lets the engine draw it as triangles. A kind added later gets its row first, and a test of piece 3 fails when one has none.

| Kind | Today | In stage 3 | Piece |
| --- | --- | --- | --- |
| `Pulled`, `Cone`, `Torus`, `Placed`; `Sweep` as a round tube; `Joined` with the seams `Sharp`, `Round`, `Chamfer` | recipe | recipe, any number of steps | 3 |
| `Joined` that keeps what both have (Intersect) | not there | recipe | 3 |
| `HalfSpace`, `Revolved`, `Sweep` with any outline, `Edge`, `Rim`, `Lattice`, `Between` | mesh | recipe: each has a formula for its distance | 3 |
| The seams `Smooth`, `Columns`, `Stairs`, `Pipe`, `Engrave`, `Groove`, `Tongue` | mesh | recipe: each is a formula of the two distances | 3 |
| The changes `Array`, `Radial`, `Copies` | recipe, as repeated places of the shape | recipe; each copy is a placed thing with its box, and many of them are piece 10's tree | 3, 10 |
| The changes `Shell`, `Offset`, `Mirror`, `Matrix` | mesh | recipe: a step that folds space or moves the distance | 3 |
| `Deform` (bend, twist, taper) | mesh | recipe, with steps shortened by how much it stretches; past a named stretch, distances in cells | 3, 11 |
| `Relief` | mesh | by noise or a formula: the short list of instructions; by a picture: displacement | 3, 11 |
| `Tiles` (the filters, which keep distances, and sculpts) | mesh | recipe: a step that reads distances in cells | 11, built |
| `Surface` (smooth surfaces) | mesh | recipe: curved sheets, up to 16 beside each other in a step, that agree at their borders. Plain views read its distances from tiles instead | 11, built |
| `Material`, `Inside` | carried along | say which material a hit has, and what is inside | 5, 13 |
| `Unknown` | nothing, kept in the file | the same | |

Stage 5 asks for room in pieces 3, 10 to 17 ([STAGE5.md](STAGE5.md), *What stages 3 and 4 must still leave room for*). Stage 4 brings more kinds, with their rows in [STAGE4.md](STAGE4.md) (*What stage 3's engine has to hold for it*). Piece 3 leaves room for them: a step may give out more than one face near a place, and may read tiles or a table made when the step changed.

### Huge scenes

- **Copies stay a tree** (town, block, house, board), as the scene keeps them, each placed thing with its lasting id. Ids go beside, in our own tables, because the hardware's are 24 bits.
- **A page is one top structure of the ray hardware,** for one area of the world at one level of detail. Vulkan promises two levels and 16.7 million placed things in one top structure, and the town alone has more. So there are many pages, and **our own tree of areas, walked in compute, leads a ray from page to page, the nearest first.** Inside a page the hardware has its two levels: placed things (a house), and under each its boxes or triangles (the boards, each box naming its shape and its place in our own table, so a third level of copies costs no third level of hardware). A page holds at most 1 million placed things, so making or refitting its top fits in one work (the leaf test: 11 ms for 5.8 million). A far area is one page of merged things or of averages. Because our walk is in order, a ray can stop early: it still goes through every page that starts nearer than its hit, since pages may overlap, and through none that starts farther. The page it reached is a column of the path. A small scene is one page and pays nothing. Test 2 measured the same scene as one page and as 64: the 64 cost 1.26 times the one, just over the 1.2 allowed (one card, one run, with boxes by blocks). So pages are as few as they can be: neighbors are merged into one page while they stay under its limit, and piece 10 measures again with one box a shape before it fixes the limit.
- **The third way** is a page whose things are never stored, but worked out from their place when a ray comes by (it held on the 4090: 13 billion things, 26.5 ms a picture at 4K). It is taken for a kind of area if its stored pages at rest need more than the card's share for boxes, or if pages can't be made as fast as a flight turns them over (test 9). It fits behind the same walk, so it changes no other part.
- **Loaded by what rays hit,** with the camera only as the first guess. A hit that was coarser than the ray asked for writes a request; requests are loaded coarse to fine; the coarsest level of everything is always there, so there is always something to draw. Random bounce rays write no requests that would keep the far world loaded.
- **A final is not finished while it knows of a hit that was too coarse.** A sample that needed missing data is done again, never added. What doesn't fit at once is rendered in parts; if one thing alone can't fit, the render says so and stops.
- **One budget for the card,** from what the driver says is free (stage 2, piece 21). Going over means less detail in the view, never a crash. Cells are given up before boxes, boxes before recipes, the finest first, the coarsest never.
- **Far away, an average with its spread** stands for what is smaller than a pixel: color, facings, how much is covered from which side. Thinned-out things change the outline and the light.
- **In a scene beyond memory a final has levels of detail in it, whatever anyone answers.** A valley of 70 billion leaves can't be rendered without. That is the one place where the rule "a shortcut for the eye stays off in finals until the owner has answered" can't be kept, so here **the limit is a number:** piece 12 checks the average against a forest small enough to render with no level of detail at all. An average forgets which leaf hides which, and the fault that follows is a steady one, not grain: wrong light on the ground under layers of canopy (Zhou and others, 2025, in *Looked at*). So the checks are on exactly that, and an average that fails them keeps, for that area, the finer level for shadow rays.
- **What stage 2's levels keep** (pull request 56, crate `levels`): the trees of patches, their records on disk and the limit for the card stay. Choosing by the camera becomes choosing by requests. The hems at the edges of patches hide cracks from the camera and would throw shadows, so the engine never gets them: piece 26 gives it the finest patches joined to one, and piece 10 makes neighbors of other levels agree at their borders; then they go.

### Forests and valleys

Forests, jungles and open valleys are a main case (the owner, December 30, 2026). A throwaway test on the 4090 held 60 pictures a second at 4K, just about, as a preview: a river with 3.4 billion leaves, a valley with 70 billion. What it showed is the start:

- **The limit was shadows and mirroring water, not the leaves in view.** So the engine's own shadow rays and the lamp choice are measured there first.
- **Near leaves are the card's own triangles; tiny far ones are drawn by a compute program** (it was quicker below a few pixels). Pictures of twigs on flat sheets looked worst close up and are not used.
- **Rebuilding the top of the ray structure for 5.8 million plants took 11 ms a picture.** So plants in wind are grouped by area, and only what moves visibly is refitted.
- **Far trees looked too bare and grass went soft in motion.** The far average above has to fix both, and the owner judges it.
- **A speed number counts only with materials on** (the owner's question on that test).
- **What 60 pictures a second can mean, by arithmetic.** That test drew its shadows with shadow maps; with the ray hardware it held 49 and 40. A moving view at a quarter of the pixels with one bounce and two shadow rays needs about 500 million rays a second for 60, which is test 2's best case. So the jungle at 60 with the engine's own shadows will most likely need the way out named under *What could prove this wrong* (coarser leaf shadows while moving, marked; the picture at rest unchanged), and the full picture at 60 while moving is promised nowhere. The owner is told so before piece 12 starts.

### Materials

The plan calls a material worked out once for a small patch a "material card". In the code a card is the graphics card ([WORDS.md](WORDS.md)), so here and in the code it is a **swatch** (the small square of a color field in `ui` is a color swatch, and stays one).

- **One base material for an object, as the owner decided** (the plan, section 5). A material is one record of the scene with four parts: *made of* (the stuff, with real facts: density, and so weight from the object's size); *the look* of that stuff, in one surface model; *finishes* on top (worn, polished, dusty), each a look with where it lies; and *layers* with a real thickness (primer, paint, a film of oil). Nodes are a second way to write the look of the same record, so the simple panel and the node editor always show the same material. Piece 5 makes the whole record and draws stuff and look; piece 17 draws finishes and layers; painting them by hand, smart materials and the table of strengths are stage 4.
- **The look says which model it is** (Principled, OpenPBR, nodes) and keeps that model's own numbers and units. One is never turned into the other on opening. Underneath, one set of lobes serves both (OpenPBR's; Adobe's code for it is free and has a Slang form).
- **A material is data.** A list of instructions, read by a few fixed programs: solid, clear, deep, and one for nodes that send rays themselves (Bevel, Ambient Occlusion). The same list is worked out in Rust, and a test holds the two to each other.
- **A material is split in two.** What does not depend on the ray goes onto a swatch; what does (Fresnel, Layer Weight, Light Path, the camera) is worked out at each hit from it.
- **A swatch** is found by object, place in the object's own space at rest, size and facing; its key also has the material's version, the cell's version and the frame where time is read. A full key is kept: a swatch is never borrowed from another key. It holds no light. It has as many looks, each with its share, as its format says: a scratch and the paint beside it never average into a third metal.
- **Its size comes from the ray's width at the hit,** so a mirror or a lens asks for what it can resolve. Detail below that width is folded into the roughness and the shares (our own tests: one folded look was as good as 16 full ones; scratches need shares, not one roughness).
- **Never blended where the camera sees the surface.** Bounces may pick one neighbor by chance.
- **Missing swatches are filled in a run of their own,** sorted by material. A swatch is checked against the full material on a sample of hits; one that doesn't fit is split, or that spot runs the full material. Old ones are forgotten by age, and new ones have a limit a picture; in a final a path waits for its swatch, so what was stored never changes the picture.
- **Whether the camera's own hits use swatches is test 4** (4K, moving). Until the owner has seen its pairs, the camera's hits run the full material in finals.
- **Pictures** (textures) carry the name of their color space, are loaded by need like shapes, and are read at the level the ray's width asks for.

### Light

- **One list of everything that gives light:** lamps, the sky, glowing surfaces of meshes and of recipes, fire and glowing smoke. A recipe has no triangles and fire no surface, so both enter through something that can be asked like a lamp (a recipe's surface cells with their area, their glow read from the material, and from swatches once piece 7 is in; a coarse grid for fire). The old app could not let a recipe glow onto others at all.
- **Which lamp to ask:** a tree over the list on the card, by power, place and facing. It is refitted every frame for what moved or flickered, and rebuilt on the card when the list changes. On top, a table for each region of which lamps really arrived, used only to set chances. Every lamp keeps a share, so none is ever dropped, and a lamp of zero strength still gets its layer.
- **Links** (which lamp lights and shadows what) are bits in the tree, for at least 128 sets, with room for more.
- **Saved light only aims.** In finals it sets chances, or gives a first guess that rays correct; it is never seen, so it can't make a picture coarser or leak. Borrowing samples from neighbors and earlier frames is for the moving view only, and marked there. Each such helper gets in only when it is measured to reach equal grain sooner.
- **Finishing in parts.** Running sums for direct light, bounced light, through glass, under the surface and smoke, each with a second sum of half the samples. A part is judged by its share of the error of the whole, after the step to the screen. A tile may stop only when every lamp that the tree says could matter has been hit and settled, or has been tried so often without a hit that what it could still add is under the limit: after N misses a lamp's share is, with 95 of 100 sureness, under 3/N of what it would give unhidden. Stopping by the same samples that make the picture leans the result a little (known for long; Cycles does the same). It gets ever closer to the right picture, and the render says that it stopped this way.
- **Colors are three numbers;** a path turns to one wavelength only where something splits light.
- **Clamping** is a setting of the scene, for the view and finals alike (built with piece 9: *Clamp Indirect* and *Filter Glossy*). New scenes start with it, as in Blender, until the owner says otherwise; older ones have it off. Still to come: the render says how much light it took.

### Glass, smoke, hair, blur

- **Glass in glass:** each clear material has a rank and each path a short list of what it is inside, because with fields a drink reaches into its glass. A camera inside glass, water or smoke asks the field where it is.
- **Smoke and fire:** blocks with the most their density can be; unbiased steps through them; where two overlap they add; fire is in the light list.
- **Hair and curves** are our own strands with round ends, on every card.
- **Motion blur is our own:** every path has a time, boxes hold the whole movement over the shutter, and a shape is asked at the path's time. The makers' own extensions would leave other cards without.
- **Depth of field** is the path's own lens. A swatch's size follows the ray's width, not the pixel's.

### From light to the screen

- **Sums are whole numbers with a fixed point** (*Work for the card*, above); **a bad number is stopped where it starts** and never gets into a sum.
- **From the first piece the engine gives out** depth, facing, both albedos, roughness, motion, ids, a layer for each group of lamps, and the shift inside the pixel. What lies under the mouse, outlines, noise removal and mixing all read them.
- **Noise removal is free software only** (the owner, December 30, 2026): no DLSS, not as an extra. One slot, "guides in, picture out", and the memory of earlier pictures is ours. Behind it, in order: Open Image Denoise 2.5; our own reuse of earlier frames; later a small network of our own, trained on our own renders, switched in only when the owner prefers it blind. **The plain average wins as soon as the view rests,** and a final keeps its raw picture and is cleaned last and little. Pictures and guides are handed over on the card and never through main memory (Open Image Denoise 2.5 can share them with Vulkan); a copy back at every picture would be the old idle card again.
- **The moving view** works out a quarter of the pixels, shifted from picture to picture, and fills in from earlier ones. Marks, outlines, the grid and text are drawn at the full size after everything else and never get into that memory.
- **The view's picture has more than 8 bits,** and the screen's form is chosen: an HDR screen is used when it is there, and 8 bits get a dither.
- **The step from light to screen is data with a version.** The scene names it, so a better one never changes an old scene. Our own view (skin keeps its color, bright lamps roll off gently) is picked by the owner from samples; AgX, Standard and the others stay as choices.
- **A layer for each group of lamps** is raw light, as if the lamp were white at a known power: before clamping, noise removal and the step to the screen. So brightness and color can change after the render, exactly. In the view at most 16 groups are kept while the mixer is open; a final keeps them in main memory.

### What the scene must say from the start

Every later format has a step that converts (DESIGN.md, *Scene files*). What no step can add afterwards is what a file never knew, so these go in with the piece that first needs them:

- a material as one record: what it is made of with its density, its look with the model's own numbers and units, finishes, and layers with their thickness (DESIGN.md, *Materials of objects*)
- a camera as a record of its own: lens or angle, sensor and how it fits, kind, shift, clip, roll, focus, f-stop, shutter, and the picture's size
- a lamp's numbers as they were typed, with their unit
- a picture's color space; the scene's working space; the step to the screen with its version
- a lamp's lasting id, its group, and its links without a small limit
- the seed, and whether it changes with the frame
- one quality block for view and final, with the named differences
- for a render that was stopped: the build, the scene's key, sums, counts and where the random numbers stood, beside the output and never in the scene

A new tool that needs something of this kind changes this list first.

## Tests first

Piece 0. A few small programs on the owner's 4090, before the base is built, because each can change this design. They are throwaway, live in the shared files and never in this repo, use made-up scenes, open no window on that PC, and run only with the owner's leave, one at a time.
After the hang of the leaf test (two pictures of 27 s, then most likely a driver reset): **no program runs there without a limit on the work of one send (well under 2 s), lists that are cut when full, and a stop at the first picture over 0.5 s.** Every run writes load, memory and what it waited for each second.

| | Question | Passes | If it fails | Decides |
| --- | --- | --- | --- | --- |
| 1 | The rest of the shape wait: 89 shapes in one go, no waits between them, no small copies. (Run so far: 24.2 s became 1.47 s without the copy back) | all under 1 s | make ready what is in view first | 3 |
| 2 | Recipes in ray hardware: 500 parts of 50 cuts each, with one box an object, a block, a cell; our own walk without the hardware; the same scene as one page and as 64. Also a case made to be bad: rays that graze thin leaves, and 500 parts side by side through one line, with the three rules for a walk that can't be kept (a hit for now, the ray cut in half, boxes by id) | 500 million mixed rays a second with the best; fails under 200. Own walk: a fifth of that. 64 pages: at most 1.2 times the cost of one. Bad case: the longest single send stays under 4 ms, and every ray ends | race triangles that keep edges against curved sheets; the owner compares blind | 3 |
| 3 | Small stages against one program, materials read from swatches. The path has its full 112 bytes and the pixel its full sums; some paths do long work (a march that runs out, a walk); also paths of one step at the full 3840 x 2160 against a plain drawn picture | 1.2 times the paths a second, half the lanes busy in shading | one program, reordered where the card can | 1 |
| 5 | The window beside a heavy render. The main case is the render in a second process; then the view's own engine with one queue and short works, and with two queues. Each also with noise removal running and with test 2's bad case | no gap over 33 ms, 99 of 100 under 17 ms, no lost card in an hour; the longest single send is reported | shorter works; the render rests while a hand moves | 1 |
| 4 | Swatches at 4K with a moving camera: scratched paint, brushed steel, wood | twice as fast, under 3 GB, and the owner can't tell or see popping | full material where the camera looks, swatches for bounces | 7 |
| 7 | A material as data against a made program: plain, 60 nodes of rust, wood; and 200 different materials mixed pixel by pixel, where neighbors never run the same list. Also, left by test 3, in a closed room where paths live for many bounces: one program a bounce against finding and shading apart, and against a queue of their own for costly materials, with the lanes busy in shading | data under 2 times slower for the whole picture, in the mixed case too. The bounce is cut in two, or costly materials get their queue, where that gives 1.2 times the paths | busy materials get a made program in the background | 5 |
| 6 | Scratches and thin cuts through noise removal | the owner can't tell from a very long render 1 s after stopping | raw sooner; our own network sooner | 21 |
| 8 | Mixing: one lamp down and one up 2 stops, cleaned before or after the sum | not told from a long render | warn past a limit | 18 |
| 9 | A town four times the card's memory, with mirrors | no gap over 50 ms, a final with no coarse hit | a bigger always-loaded base; finals in parts | 10 |

The numbers keep those of the research page. **Test 2 between 200 and 500 million:** the recipe stays and the base is built on it; the race against triangles is then run as a lead and not as a need, and the first reading against the old app (piece 28) is taken as early as it can be. By arithmetic, at 3840 x 2160 and about 8 rays for a path, 200 million rays a second are 3 paths a pixel each second and 500 million are 7.5. **1, 2, 3 and 5 come before piece 1;** their results are written into this file in one small change, with the same reviews as this one. The others run inside the piece they decide, before that piece builds on the answer.
On the same runs, as leads: the lamp proof with many lamps, and the never-stored town against a stored one.

### What the tests said

Tests 1, 2, 3 and 5 ran on December 31, 2026 on the owner's two PCs, an RTX 4090 and an RTX 4080 (driver 617.24), at 3840 x 2160, each way for 4 seconds, single runs. The programs and their notes are in the shared files, `orrastra/picture-engine/piece-0` and `piece-0-more`, and the reports of both PCs in `piece-0-more/reports`. No run was stopped by its limit and no card was lost. Rays are in millions a second.

| Test | What ran | 4090 | 4080 | Says |
| --- | --- | --- | --- | --- |
| 1 | 125 shapes into 1.6 million cells, in one go | 0.01 to 0.09 s | 0.01 s | passes; the shape wait is gone. (0.09 s in the first runs after a start, 0.01 s later) |
| 2 | one box a shape | 1565 to 1619 | 997 to 1370 | passes 500 million; this is the layout |
| 2 | a box for each block of cells | | 724 to 901 | out |
| 2 | a box for each cell | | 382 | out |
| 2 | our own walk, no hardware | 1041 | 961 | 0.64 to 0.70 of the best; a fifth was asked |
| 2 | thin leaves, our own walk | 844 | 564 | 0.35 and 0.28 of the best |
| 2 | 500 parts in one line, one box a shape / own walk | 3823 / 3042 | 2828 / 2364 | no bad case as built: the first part hides the rest |
| 2 | 64 pages against one (blocks) | | 573 against 724 | 1.26 times the cost; 1.2 was allowed |
| 2 | the three rules, one box a shape, all goes of a ray in one program | 640 | 557 | 0.40 and 0.56 of no rules; 155 and 133 rays given up after 64 goes |
| 2 | the same, creeping rays count as touching sooner (no cap) | 1232 | 860 | 0.76 and 0.86 of no rules; none given up; for the moving view only |
| 2 | thin leaves (4000 plates): no rules / rules / rules with touching sooner | 2444 / 1055 / 1486 | 1993 / 988 / 1126 | 0.61 and 0.57 of no rules; 1 ray given up on each card |
| 2 | thin leaves, rules with boxes by blocks | 35 | 32 to 44 | not usable; the cause is not known |
| 3 | paths of 3 bounces, strips of 64 rows: one program / a program for each kind of step / one a bounce | 87 / 64 / 74 | 75 / 57 / 63 | 0.73 to 0.76 and 0.83 to 0.85 of one program; 1.2 was asked |
| 3 | the same, strips of 256 rows | 128 / 102 / 115 | 107 / 81 / 84 | 0.75 to 0.80 and 0.78 to 0.90 |
| 3 | the same, 6 bounces, 64 rows | 57 / 41 / 48 | 52 / 38 / 44 | 0.72 to 0.74 and 0.84 to 0.85 |
| 3 | longest send, 64 rows, 3 bounces | 72 / 8 / 6 ms | | not a fair number: one program ran first, on a card still asleep (210 MHz against 2700) |
| 3 | run again with the order turned round, 64 rows: paths, and longest send | 92 / 64 / 70; 6.8 / 6.5 / 52 ms | 79 / 56 / 62; 13.5 / 7.0 / 13.3 ms | the long send is always in the first picture of whichever way runs first. Awake, one program's sends are no longer than the others' (middle send 3.1 / 4.5 / 4.1 ms) |
| 3 | the same, 256 rows | 136 / 103 / 108; 15.6 / 15.8 / 89 ms | 106 / 78 / 86; 18.0 / 21.0 / 19.6 ms | 0.73 to 0.76 and 0.80 to 0.81 of one program |
| 5 | a stand-in for the window, 60 small pictures a second beside the render for 3 minutes; from asked to done | | 99 of 100 under 11.1 ms, longest 15.9 ms | passes so far; in a second process 2.5 and 11.2 ms |
| 5 | the same for an hour, in one program | | 216,001 pictures; 99 of 100 under 11.4 ms, longest 19.9 ms, 8 over 17 ms, none over 33 ms; the render beside it 1386 million rays a second, card at 97 % and at most 71 °C | passes: no gap over 33 ms, no lost card |
| 5 | an hour with the render in a program of its own | | 216,005 pictures; 99 of 100 under 2.43 ms, longest 12.1 ms; the render 1198 million rays a second, 14 % less; longest send 23.4 ms | passes, and disturbs the window far less than in one program |
| 7 | 200 materials mixed in a closed room at 3840 x 2160, by piece 5's real materials: as data / by programs made for them | | 103.9 / 103.2 million bounces a second | 0.99 times the time; under 2 was asked |
| 7 | chalk / half coated plastic / half brushed metal / wood / rust, each alone | | 131 / 110 / 139 / 97 / 88 | mixed they come to 0.95 of what they would one after the other, so a queue for costly ones could win 5 % at most: 1.2 was asked, none is built |
| 7 | a material as full as one can be (255 reliefs of 8 octaves) | | 13.2; longest work 5.7 ms | the works shrink as they should; longest in the whole test 10.2 ms |
| 7 | until the programs are ready, the first time on a PC | | 5.0 s as data, 4.5 s made | see below |

What they changed in this file: **one box for each shape** (*Shapes on the card*); **one program for a bounce,** with queues only between bounces and for long work (*Work for the card*); **a creeping ray goes to the queue for long work, and counts as touching sooner in the moving view only** (rule 1); **as few pages as can be** (*Huge scenes*). The format of a path, a shadow ray and a pixel is as it was.

What they did not answer:

- **The longest single send in the bad case under 4 ms.** The test sized its strips for 6 ms and its longest sends were 12 to 21 ms with one box a shape, and 238 to 259 ms for the rules with boxes by blocks on leaves. The size of a work from the worst it can cost is piece 1's, and its check is this number.
- **Half the lanes busy in shading** was not measured, and the test's materials were stand-ins (4 looks, and 96 for one part in 8). Test 7 did with real ones.
- **Whether both box layouts give the same hit.** With 6000 looks a ray, one box a shape and boxes by blocks still differ in 0.15 % of the pixels of a picture of leaves (software driver). Piece 3's check against the `Gauge` finds which is right.
- **Why the plain walk and the walk with the rules differed in 0.15 % of the pixels of the leaves picture,** in 9 of 10 with the rules darker, single pixels in shaded leaves: found on the 4080. A ray that starts on a thin leaf and meets that leaf again would do that. Piece 1's walks have a test that none does (`no_ray_meets_the_thin_plate_it_starts_on`), and both give the same hits.
- **Why the rules cost so much.** One ray in a thousand needs a second go, yet the walk with the rules gave 0.76 of the plain walk's rays on parts and 0.61 on leaves. The plain walk lets a march that runs out pass through, which is quick and wrong. Piece 1 does without the rules (*Every loop has an end*).
- **What of the tests' own rows did not run.** Test 3: the path of one step at the full 3840 x 2160 against a plain drawn picture (piece 4, which has both); long work in some paths, and whole-number sums (piece 1). Test 5: noise removal beside the render (piece 21), test 2's bad case beside it (piece 1), two queues (piece 1). Test 3 also measured mostly first hits: in its open scene under 1 path in 100 went past its first bounce in the last strip, and a "bounce" send held all bounces of its strip. Piece 1 did the ways of cutting a path up in a closed hall, and piece 5 test 7 in a closed room. Finding and shading as two programs was not tried on a card: with 5 % to win from sorting, there is little for it to bring.
- **The programs of the engine take 5 s to make** the first time on a PC (after that they are kept on disk). Nobody waits for that: the first look is a small program of its own and is made first, the others beside it on another thread, and meanwhile the picture is that first look. How long that one takes on a real card now that it knows all materials is not measured yet (piece 4). If it is felt, the bounce is what to make smaller: thin films and the way from the inside out are the parts that few scenes use, and can become a second program that takes over once it is ready.
- **Bad cases.** Piece 1 ran them on the 4090 at 3840 x 2160: a corridor of 100 m seen along its wall 13.9 million paths a second with 8,773 slow ones in a million rays, a sun low over a floor 460, through 40 plates with a slot 312, through 500 of them 134, 20,000 thin leaves 332. Every ray came to its end, and no work took longer than 8.1 ms.
- **Which body recipes use.** Settled by piece 1: every ray asks the hardware first, and only one that is too much for it takes our own walk. Our own walk alone gave 0.66 of the paths in the open hall and 0.93 in the closed one, and is what a card without ray hardware gets.
- **Rays given up.** Rule 3 was not in the test, and rays still ran out of their 64 goes (155 in a run with the rules, 1 with touching sooner).

Two faults the tests found: a hit where a shape has no slope gave a facing that is not a number, and with it black pixels (the same line is in `field.slang`; fixed there in a pull request of its own); and the test's own report of how long the processor waited was never filled in. A hit's facing is checked for bad numbers where it is made, from piece 1 on.

## Samples for the owner

Looks are the owner's to judge (the plan, rule 9): numbers first, then blind. Pairs are shuffled, each is shown both ways around, some pairs are the same picture twice, and the answer is kept back until the owner has replied. Piece 2 builds the tool: it writes numbered pairs and short clips for the chat, at the same zoom and through the same step to the screen, with crops enlarged 3 times, and keeps the key apart. 15 right of 20 is past chance.

Everything shown is of scenes made for testing. A picture of a private scene is made on the owner's PC only, is shown only where the owner has allowed it, and never gets into this repo, a test, a log or a build.

| What is judged | Piece | Until the answer |
| --- | --- | --- |
| Swatches against the full material where the camera looks, still and moving | 7 | full material in finals |
| Far scratches and grain: a calm shine, or sparkles as in Blender | 7 | calm |
| A stand-in against the recipe, only if test 2 fails | 3, 11 | the recipe |
| Far leaves, fences and clutter: a steady average, or thin pieces that sparkle | 12 | average |
| Far trees and grass in the river and the valley | 12 | the numbers of piece 12 hold; the owner's answer at the stage's end |
| A town too big for the card, in the view: coarse for a moment with a sign, or wait | 10 | coarse with a sign; finals always wait |
| The moving view: borrowed and smooth, or grainy and honest | 4, 21 | smooth while moving, raw at rest, a key for raw |
| Scratches and thin cuts after noise removal | 21 | the plain average wins at rest |
| New materials behave like Principled or like OpenPBR | 5 | Principled; old scenes keep theirs either way |
| Clamping of sparkles in finals | 9, 19 | on in new scenes, set per scene |
| Our own step from light to screen, against AgX, Standard and the others | 22 | Answered: new scenes begin with our own (DECISIONS.md) |
| Mixing lamps after the render against a new render | 18 | mixing warns past 2 stops |
| Flicker in a moving final with hair and smoke | 28 | more samples, no cleaning of that part |
| Wood; then skin, when the owner is ready | 17 | wood as the plan's test; skin parked |
| Our own network for noise removal, when there is one | after the stage | Open Image Denoise |

## Checklists

**Small things are part of done,** as in stage 2. Every piece names its lines. Its pull request goes through them line by line: *works*, *not needed because*, or *comes with piece or stage X*. A reviewer tries five lines at random, and an empty answer blocks. Where a list and this file disagree, this file is asked first, and the answer goes into both.

The lists are in the shared files: `orrastra/picture-engine/` (E light, G shapes, K materials, N clean picture and color, L lighting tools) and `orrastra/tool-details/` (lists 01 to 12). The piece numbers inside the five engine lists are the plan's seven; this table replaces them. In a list of tool-details a range means the lines in it that are marked stage 3. Lines of L that are marked stage 4 (aiming, rigs, light from a photo) stay there.

| List | Its lines go to |
| --- | --- |
| E Light | E-002, E-007, E-009 to E-015, E-049 to E-052, E-055, E-077, E-081, E-084, E-085 to 1; E-016, E-058, E-078 to E-080 to 3; E-001, E-003 to E-006, E-008 to 4; E-060, E-061, E-082 to 5; E-017, E-018, E-020 to E-034 to 8; E-083 to 11; E-056, E-057, E-059, E-062, E-064 to E-066, E-075 to 13; E-019, E-067 to E-070 to 14; E-074 to 15; E-071 to E-073 to 16; E-053, E-054 to 18; E-042 to E-048, E-063 to 19; E-035 to E-041, E-076 to 20 |
| G Shapes | G-094 to 1; G-001 to G-023, G-025, G-026, G-028 to G-037, G-039, G-042, G-050, G-096, G-098 to 3; G-089 to G-093 to 4; G-038, G-044 to G-046, G-052 to G-068, G-071 to G-074, G-095, G-097 to 10; G-027, G-043, G-047 to G-049, G-051, G-075 to G-077, G-080, G-083 to G-086, G-088 to 11; G-069, G-070, G-087 to 12; G-024 to 13; G-081, G-082 to 14; G-078, G-079 to 15; G-040, G-041 to 16 |
| K Materials | K-117 to 1; K-001, K-002, K-004 to K-020, K-023, K-077 to K-080, K-082, K-083, K-086, K-116, K-118, K-120 to K-122 to 5; K-027 to K-038, K-040 to K-048, K-051 to K-058, K-064 to K-072, K-130 to K-132 to 6; K-062, K-063, K-075, K-076, K-087 to K-089, K-103 to K-115, K-119 to 7; K-084, K-085 to 8; K-039, K-059 to K-061 to 10; K-073, K-074 to 11; K-100 to 12; K-003, K-024 to K-026, K-081 to 13; K-049 to 14; K-050 to 15; K-021, K-022, K-090 to K-099, K-101, K-102 to 17; K-123 to K-129 to 25 |
| N Clean picture, color | N-012, N-068, N-071, N-072, N-079, N-088 to 1; N-089 to N-093 to 2; N-001 to N-006, N-008, N-009, N-023 to N-028, N-030, N-033 to N-035, N-037 to N-039, N-073 to N-076, N-080 to 4; N-077, N-081 to 10; N-031, N-032 to 16; N-029 to 18; N-007, N-011, N-036 to 19; N-013 to N-022, N-057 to N-067, N-069 to 21; N-040 to N-056 to 22; N-010, N-070, N-078, N-082 to N-087 to 23 |
| L Lighting tools | L-063 to 1; L-013 to 4; L-025, L-027, L-031 to 8; L-016 to L-021, L-023, L-024, L-026, L-042, L-043 to 9, and L-022 if stage 2 left it; L-028 to 14; L-032, L-033, L-035, L-037, L-040, L-064, L-065 to 18 |
| 08 Light, camera, rendering | R-177 to 1; R-034, R-037, R-038 to 8; R-002 to R-029, R-046 to R-055, R-186 to 9; R-176 to 14; R-069 to R-074, R-103 to R-105 to 16; R-035, R-036 to 18; R-128, R-129, R-132 to R-137 to 19; R-130, R-131 to 21; R-056 to R-060, R-170 to R-175, R-178, R-183, R-184 to 22; R-088, R-107 to R-121, R-153 to R-169, R-179, R-181, R-182 to 23; R-122 to R-127, R-138 to R-152, R-180, R-185 to 24 |
| 02 Selecting, undo, numbers | S-006, S-008, S-018, S-036, S-038, S-049, S-093 to 4; S-027 to 5; S-076 to 9 |
| 03 Files and scene list | F-028, F-088, F-156, F-157 to 23 |
| 04 View and window | V-031, V-032, V-036, V-060, V-061, V-064, V-065, V-075, V-077, V-078, V-183, V-196 to 4; V-120, V-121, V-182 to 6; V-194 to 22 |
| 05, 07, 10, 11, 12 | C-190 to C-192, P-174, W-086 to 4; P-175 to 5; T-175 to 16; W-059, W-064, W-138 to 10; T-186 (the edge drawn with its real thickness; the finish itself is stage 5), W-057 to 11; X-080 to 24 |
| Handed on by stage 2 | Lines marked stage 2 that the check of the foundation left to this stage: O-007 by density, P-141 (default material) to 5; P-125 (missing picture), V-118 (saved colors), V-119 (eyedropper) to 6; F-099 for materials and pictures nobody uses, to 5 and 6; R-054 (missing sky picture), L-022 (IES files travel with the scene) and lamps in F-155's counts to 9; card memory in F-155's counts to 10; X-030 (scripts at a render and at a frame change) to 23 |

**Cameras.** List 08 marks most camera lines stage 4, while the old app's cameras are due in this stage (`tests/old-app/coming.tsv`), and pieces 16 and 23 can't work without a camera. So: piece 27 makes the camera's record with every setting those lines name, each to be typed as a number, and the old app's camera nodes and commands. The tools around them (focus by a click, a kit of lenses, guides, walking with the camera, moves by hand) stay stage 4 with their lines; the list says so at its camera sections.

**The old app's 80 entries for this stage** in `coming.tsv` (each stage settles its own when it starts): the 14 camera commands and 10 `camera_*` node types to piece 27; `render_takes`, `render_final` and the two render settings commands to 23; the 15 commands for lights and world to 9; the 27 `look_*` node types to 6. Moved by this change: the 8 `photo_*` commands and the node `photo_match` to stage 4, where light from a photo is, and `start_recording` to stage 5, because it saves a simulation.

A list that arrives or changes later gets its line here before the piece it falls to starts.

## The pieces

One pull request each. **One writer for each part of the code**; otherwise as many side by side as the table allows. A file outside one's own part gets only the lines that connect it. New crates are named here because each has a real edge; a piece that finds it doesn't need one leaves it out.

| | Piece | Own part | Needs |
| --- | --- | --- | --- |
| 0 | Tests on the 4090 | shared files, not this repo | |
| 1 | The base | new `render` (paths, queues, sums, random numbers, pages); `gpu/card.rs`, `gpu/work.rs`; the log's new columns | 0 |
| 2 | Judging | `tests/pictures`, `ci`, new `render/judge` | nothing for its measures and pairs; 1 for the picture checks |
| 3 | Recipes in full | `field` (cells, `field.slang`), `render/shapes` | 1 |
| 4 | The view is the engine | `view`, `window/view_pen.rs`, `window/overlays.rs`, `window/ai_eyes.rs` | 3, 26 |
| 5 | Surface models | new `material`; materials in `scene`; `window/panels/material.rs` | 1 |
| 6 | Material nodes and pictures | `material/nodes`, `material/pictures`; their node types | 5 |
| 7 | Swatches | `render/swatch` | 3, 5 |
| 8 | Which lamp to ask | `render/lights` (the list, the tree, and how each kind of lamp is asked) | 3, 5, 26 |
| 9 | Lamps and sky | lamps and world in `scene` and `core`; `window/panels/light.rs` | 5, 8 |
| 10 | Huge scenes | `render/loaded`, `levels` | 3, 5, 6, 26, and stage 2's piece 21 |
| 11 | Meshes, points, scans, stand-ins | `render/other`; `view/surfaces.rs` and `view/making.rs` go | 3, 5, 26 |
| 12 | Forests and valleys | `render/leaves`; *File > Forest* | 4, 10, 11 |
| 13 | Glass and liquids | `render/clear` | 3, 5 |
| 14 | Smoke, fire and fog | `render/smoke` | 5, 8 |
| 15 | Hair and curves | `render/hair` | 5, 26 |
| 16 | Motion blur and the lens | `render/time`; blur and focus in `window/panels/camera.rs` after 27 | 4, 11, 27 |
| 17 | Under the surface, layers, finishes | `material/deep`, `material/layers` | 6, 7 |
| 18 | Light groups and mixing | `render/layers`, `window/mixer.rs` | 8 |
| 19 | Finishing in parts | `render/finish` | 5, 8 |
| 20 | Saved and borrowed light | `render/aim` | 19 |
| 21 | Clean picture | new `denoise` | 4, 23 |
| 22 | Light to screen | `gpu/screen.rs`, new `color`; `window/panels/color.rs` | 1 |
| 23 | A render from start to file | new `output`, `core/render.rs`, the render process; `window/panels/output.rs` | 1, 27 |
| 24 | Render window, passes, compare | `window/render.rs`, `render/passes` | 4, 23 |
| 25 | Materials in and out of files | `material/files` | 6 |
| 26 | Plain geometry | `render/plain` | 1 |
| 27 | Cameras | cameras in `scene` and `core`; their node types; `window/panels/camera.rs` | 1 |
| 28 | Against the old app, and the long runs | `tests/old-app/finals`; results in the shared files | 2, 7, 8, 9, 23 for the first reading on the hall; 6 and 27 for the old finals; its last run needs all |

Numbers are names, not the order; 26 to 28 came in review. **Who writes a panel:** the piece that brings the settings, in a file of its own under `window/panels`, named in its part above; the list that panels hang in has one entry a line.

Lists that many pieces add to (the stages and their queues, what the engine gives out for each pixel, node types, DECISIONS, WORDS, `about.toml`, the names of tools) have one entry a line, sorted.

**Order.** 0 first, and beside it the part of 2 that needs no engine (the measures and the blind pairs), so that tests 3 and 4 can already use them; the tests' answers are written in here. Then 1 alone: it is the shared interface (what a ray meets and how it goes from page to page, where the camera's first hit comes from, a stage and its queue, what a path, a shadow ray and a pixel hold, time in the ray, the quality block), and gets the core design review before anything is built on it. When 1 is in: the rest of 2, and 3, 5, 22, 26 and 27, side by side. Then, each as soon as what it needs is in: 4, 6, 7, 8, 11, 13, 15, 23; then 9, 10, 14, 16, 17, 18, 19, 21, 24, 25; then 12 and 20. Piece 28 takes its first reading as soon as 7, 8, 9 and 23 are in, and its last at the end. Then the clean-up pass.

**Reviews.** Every piece: a fresh Opus session. Second review by Fable for all that touch the card, threads or saved files, which is every piece but 2, 9, 25, 27 and 28; of those five, the parts that change a scene's file.

**Tests.** All checks on GitHub stay under 15 minutes together. Pictures in the checks are tiny (about 256 x 144), with a fixed seed, on the software driver, one for each behavior, compared with stored ones by FLIP; where a property says it, no stored picture is needed (noise removal off is the raw picture; a region is the same pixels as the whole; the layers add up to the picture; no bad number; the view at rest is the final). A piece that adds more than 30 seconds to a job makes something else quicker or splits the job. Long reference renders and everything about speed run by hand on a real card, at milestones, with leave.

**Test scenes,** all made by code, nothing private: the storage hall of stage 1; the town of stage 2; a bench of materials (scratched paint, brushed steel, wood, wax, a glass of water); a hall of 2,000 lamps, 500 of them moving or flickering; a lamp behind a keyhole; a river in a jungle and an open valley (*File > Forest*); a small forest that fits with no level of detail, as the reference for averages; the bad case for rays (grazing thin leaves, 500 parts through one line); a wall of 200 materials mixed pixel by pixel; and the hall written as a scene of the old app, for piece 28.

### What changes in the foundation

What [DESIGN.md](DESIGN.md) says of stage 2 today, and the piece that changes it. Old code goes with the last piece that needs it, never before.

| Today | With stage 3 | Piece |
| --- | --- | --- |
| Everything on the card belongs to the painter | The engine's thread owns the engine's things; who sends when, the hand-over and the order at a lost card are written down | 1 |
| `view::draw(work, image, camera, state)` draws the view inside the painter's work | The engine draws into images of its own; the painter takes the newest finished one and never waits. Stage 2's `draw` stays until 4 | 1, then 4 |
| Programs are made when the window opens, side by side, while the drawing thread waits | The program for paths of one step is made first and alone gives a picture; the others come behind it, and a way of looking whose program is not ready says so | 1 |
| The card's memory has one limit and one pool (`card_limit`, `store::CardMemory`, `Pool`) | The same; everything the engine keeps goes through it | 1 |
| `view.slang` draws shapes, meshes, dots and lines; `ViewPen` adds 16 shifted pictures at rest | The engine draws them; the sum at rest replaces the 16 pictures | 4, when 3 and 26 are in |
| What the card can't draw from a recipe is a mesh made in main memory (`view/surfaces.rs`, the choice in `view/making.rs`) | Kind by kind it gets its own form (*Which shape is drawn how*); the mesh route goes with the last kind | 3, then 11 |
| A recipe on the card has at most 128 steps, in the view (`field.slang`) | Any number: done in the engine, gone from the view with piece 4 | 3, 4 |
| **A click asks the shape itself, never a stand-in** (`view/meet.rs`) | **Stays.** Clicks, the box pick and what is hidden keep asking the scene. The ids the engine gives out are for outlines and for what lies under the mouse in the picture; a test holds the two to each other | 4 |
| Big geometry is drawn from trees of patches with hems, chosen by the camera (pull request 56) | *What stage 2's levels keep*, above | 26, then 10 |
| A picture for an AI program opens a card of its own (`window/ai_eyes.rs`) | It asks the running engine for one picture through another camera: same scene on the card, no second copy. With no window, the render process makes it | 4 |
| The view's picture has 8 bits | More, and the screen's form is chosen. Piece 22 built both; the main window takes them up when its 3D view is the engine | 22, 4 |

### 0. Tests on the 4090

See *Tests first*. *Passes if* tests 1, 2, 3 and 5 have run with their reports in the shared files, and this file says what each changed. They ran on December 31, 2026 (*What the tests said*).

### 1. The base

*A person can* see the storage hall as a picture made of paths, grainy and getting cleaner, in a test window and from the command line, while the window keeps its pace.

How it is built is in [DESIGN.md](DESIGN.md), *The picture engine*. Shapes are as stage 2 draws them, with one plain material, a sun and an even sky; the 3D view is not changed yet.

*Passes if* the same seed gives the same bits twice on the same card and driver, also with the works cut to other sizes and the stages run in another order, and on a second driver the same picture within grain by piece 2's measure; a scene made to have endless marches, and the bad cases for rays (a corridor of 100 m seen along its wall, a sun low over a floor, a ray through many boxes that hits nothing), end every work in time and every ray in the end, with the same hits as the `Gauge` and the count of rays given up in the pull request; a card lost in the middle goes on from the last sums; the window shows a picture before the last program is made. On the owner's PC, with leave: **cold,** with nothing stored for this build, a picture of one-step paths within 1 s of the window and everything ready within 5 s, and at later starts within 0.5 s; the window's gaps stay as test 5 passed them for an hour beside the render, also at a first move after 10 s of rest; and the card is busy as *Keep the card busy* says, with the log's table in the pull request.

*Measured* on the RTX 4090 with a window at 4K beside a render that never ends, 2 minutes: 7,166 pictures, half under 17.0 ms, 99 of 100 under 21.4, longest 38.5 and 3 over 33; from asked to done 99 of 100 under 80 ms, since the window's work waits behind the render's works in the one queue. The render does 59 M paths a second meanwhile, the card busy 91 % of the time, its longest work 8.2 ms. An eye that turns with every picture holds 60 too, none over 33 ms. The first move after 10 s of rest does not pass: 166 to 319 ms (piece 4). On the RTX 4080 at 4K, without a window: 266 M rays a second in the open hall and 88 in the closed one, where works of 8 ms do 106; none given up, no mistake counted.

### 2. Judging

*A person can* make a very long reference render with one command, compare two pictures with numbers that see what eyes see, and get blind pairs to show.

Built. How it works is in [DESIGN.md](DESIGN.md), *Judging pictures*: the measures, the reference, the picture checks of the automatic build, what a shortcut may differ by, and stage 2's pictures of the cutting trial, which wait for piece 4.

*Still to be done by others:* a clip is judged by the flicker measure once piece 23 renders clips; the command for a reference looks through a scene's own camera once piece 23 renders with one.

### 3. Recipes in full

*A person can* see every shape that has a formula drawn from its recipe, with any number of steps, exact at any zoom and any distance from the middle of the scene, and cut or drag it without a wait.

Cells in levels with lists of any length; making ready on the card in slices; one box for each shape, and more boxes where a shape's box is mostly empty (a ring, a long beam on a slant) and that is measured quicker; the recipe's bounds over a stretch of a ray, tried as the exact way to clear a ray that runs beside a wall in one look; the two bodies; one box while dragged; joins that keep what both have (Intersect) and the rest of the joins; formulas and noise; the numbers; every row of *Which shape is drawn how* that names this piece. The kinds that wait for piece 11 keep stage 2's mesh, and so do `view/surfaces.rs` and the choice in `view/making.rs`. Until piece 4 the view people work in is still stage 2's; it draws the new kinds as it did.

*Passes if* every kind of shape, change and seam in the code has its row, and each row of this piece its test; thousands of chance shapes give the same hit on the card as the `Gauge` gives in Rust, within the tolerance, in both bodies; the painted bench looks the same at 0, 1 km and 100 km from the middle; a shape of 10,000 steps is drawn; on the owner's PC, with leave: the hall's shapes are ready in under 1 s, moving one cut in a part of 500 steps shows a right picture in 16 ms, and rays are as test 2 passed them.

How it is built:

- **A shape is written as steps the card reads** (`field::Written`, src/written.rs): one row of numbers a step, in the order they are worked out, with values put aside where a join has two sides. Every step of [the table above](#which-shape-is-drawn-how) that has a formula is one. Lengths are in units of a thousandth of the shape's size, counted from its middle, so a shape is as exact 100 km away as at 0. Copies are written once and placed many times.
- **The value of a step comes with how far around nothing is** (`Value` in recipe.slang): how fast it can grow, and where two ends of something bent meet, how near it jumps and to how little. So a ray is never told of more room than there is.
- **Cells in three levels, 4 x 4 x 4 at a time** (cells.slang). A cell goes through its parent's list and works out between which two numbers each value lies anywhere in it. What can't change the surface is left out, also in the middle of nested joins. How far from the surface a value still matters goes by what comes after it, and beside the middle of a bend that is many times as far. A cell with at most 4 steps is not cut again. A list has any length. The card does it in works of a set size, so a shape of 10,000 steps never holds it up.
- **A march works out a value in one place of the program,** whatever it is for: a look, coming nearer, or checking a hit. Written out for each, the program was six times as long, and took a minute to get ready on the software driver.
- **Plain solids have a short way of their own** (`simple` in recipe.slang), for a list that needs nothing put aside. Nearly all lists are such, and the memory the others need made every ray slower.
- **The box around a shape is hardly larger than the shape.** A thousandth of its size more, and a ray low over a flat top stayed inside and crept. Of what has no end 50 m to each side are shown. Of something bent, whose surest box can be far too large, it reaches half the shape's size past the box it says it has.

*Measured* on the RTX 4090 at 3840 x 2160, single runs, against the simpler recipe of piece 1: open hall 78 million paths and 438 million rays a second (68 and 382 before), closed hall 27 and 195 (17 and 125), a sun low over a floor 444 million paths (433), 500 slots 122 (130), 20,000 leaves 263 (294), by our own walk the open hall 36 (42). The hall's 2,406 forms are ready after 31 ms and take 20 MB. One cut moved, to the end of the first picture, middle and longest of the times: 50 cuts 6.9 and 8.1 ms, 500 cuts 8.6 and 10.0, 10,000 cuts 47 and 51. The slowest left is a corridor along its wall: 13 million paths a second (14 before), with 8,800 rays in a million too long for one go.

*Measured again* once the surface models of piece 5 were in: they took the open hall from 68 to 32 million paths a second and the closed one from 17 to 11. With only those rays asking whether they start inside of something that can, and with the hall in its old chalk, it is 58 to 60 and 21 to 22 (45 and 20 when every ray asked). Trials on the same card then held three ways of cutting the bounce up against the one program, in turns: open hall 55 as it was, 61 with finding, shading and shadow rays each apart, 65 with all rays in one program and shading in another, and 73 with only the shadow rays apart, which is how it is now. Closed hall: 20, 20, 20 and 24. With the slow rays beside the quick ones, and each of them doing an eighth as much in one work as before, it came to this, before and after, each twice in turns: open hall 54 and 76, closed hall 20 and 27, a closed room of chalk 73 and 89, one of 200 materials 37 and 41, in the sun under six panes of glass 34 and 35, under six half open sheets 21 and 22, along the wall of a corridor 7.6 and 62, through 500 slots 127 and 202. A sixteenth, which is how it is now, was then held against the eighth: open hall 76 and 78, closed hall 27 and 35, room of chalk 89 and 96, 200 materials 41 and 44, panes 34 and 34, sheets 23 and 23, corridor 62 and 65, slots 201 and 226, the same picture to the bit. Shading alone takes 1.9 ms for a million bounces there. A path that starts in a corner, less deep inside of a neighbour than the question tells apart, counts as outside.

What is not done, or is not known: a second box for shapes that leave theirs mostly empty, and the bounds over a stretch of a ray. Both are ways to be quicker. The second is the one to try for the corridor, and for cuts in parts of thousands of steps nothing is tried yet. A ray may miss a dent that it only grazes by up to a 20,000th of a shape's size. Rarely it is more, a thousandth of the size at most as far as thousands of chance shapes showed, where a shape is bent so that its own distance jumps or is stretched. Inside a few such shapes, as inside a bar laid back over itself, a ray in glass creeps to where it comes out, and takes thousands of goes. A shape with more than 12 values put aside, or 4 bends inside each other, is left out; `Written::all` says why, but nobody shows that yet.

### 4. The view is the engine

*A person can* work in the 3D view as before, in Solid and in the full picture, and what rests there is what a final will be.

The view asks the engine; in the full picture fewer pixels and borrowed light while it moves, in Solid every pixel always; the plain sum at rest; what restarts a picture and what must not; outlines, edges of a recipe, X-ray, marks and what lies under the mouse from what the engine gives out, at the full size; a region; pausing; a picture for an AI program from the running engine. **The first picture after a rest is a small one.** A card without work goes to sleep after about 5 s (RTX 4090: 210 MHz for 2,700), and the first look at a 4K picture then takes 190 to 260 ms, where it takes 8 awake. A little work now and then doesn't keep it awake, not even every 50 ms (piece 1's test); so the first look after more than 2 s asks for one pixel in 64, which even a sleeping card has in time, and the next ones get finer as it wakes. That holds in Solid too. **The point the card counts from moves with a margin.** It is the nearest corner of a 64 m grid now, so an eye that goes to and fro across the middle between two builds every thing's place anew each time; the old one has to hold until the eye is 48 m away. **The engine takes its share of the card's memory:** a `CardShare` from the desk's `CardMemory`, told what `Tracer::memory` says, as the levels of detail do; until this piece nothing in the program itself runs the engine. What an engine takes is already missing from `Card::memory_free`, by which the view's shapes give way, but not yet from a limit the person set. Clicks keep asking the shape itself. Objects that aren't loaded stay boxes in the view, but a final has their shapes: `Parts::wants` leaves them out for both today. Stage 2's own drawing (`view.slang`, `ViewPen`'s 16 pictures) goes; nothing a person could see in stage 2's view is missing after it, because meshes, dots, lines, copies and levels come through piece 26.

*Passes if* a view left at rest and a final of that frame agree within grain; exposure, the step to the screen, marks and the mix of lamps never restart a picture, and a changed lamp shows within a few pictures; what a click picks and what the picture shows there are the same thing, on thousands of chance clicks; every kind of thing stage 2's view drew is in the picture. On the owner's PC, with leave: every case of the cutting trial at 3840 x 2160 is no slower in Solid than stage 2's view, **and its edges while moving are no worse than in the pictures piece 2 stored** (a thin cut stays whole in the drag, by the worst tile); **edges that come to a knife's edge are straight at rest:** a cube of 1 m with a round hole of radius 0.506 m through it, so that four posts with upright edges of nearly no thickness are left, has ragged ones in stage 2's view, though the recipe is exact; the full picture keeps the window's pace; and the first move after 10 s of rest shows within 33 ms.

It comes in several pull requests. **The first is in: the full picture** (*Rendered* in the 3D view, [DESIGN.md](DESIGN.md), *A rendered view*). **The second is in too: the engine draws Solid** ([DESIGN.md](DESIGN.md), *The views and the engine*), all but large geometry. The third gives it levels of detail for that and takes stage 2's drawing out. Then come the looks of a modeler in Solid (cavity, MatCaps and a studio light, more ways to color, which way faces look, edges over Solid), and the rest: pictures for AI programs from the running engine, a region, pausing, light past white on an HDR screen. A part of 500 cuts, of which one is dragged without a stop, keeps all of its holes (`render/tests/solid.rs`).

**Why rays, and not drawn boxes.** Solid was tried both ways on the RTX 4080 at 3840 x 2160, in all 57 cases of the cutting trial. Drawing the boxes is quick from far and slow from near, where many boxes cover each pixel; rays need no second way for X-ray, marks and copies. With blocks of 16 x 16 pixels going through empty space together, rays are no slower than stage 2's view in 54 of the 57, and all 19 close ones, the slowest, take under 16 ms. **How the edges were judged:** stage 2's drawing at four times the size says what there is to see. At rest the engine is closer to it in every case. While something moves its average is closer in every case too, but in 18 the worst tile is further off, by 0.019 at most: a crease thinner than a pixel comes out as dashes, and where they fall is chance. Two or three rays for each pixel did not change that, so there is one.

### 5. Surface models

*A person can* give an object its one material, say what it is made of and how it looks in either model, and read its weight.

The material's record with its four parts (made of, look, finishes, layers), of which this piece draws the first two; weight from density and size; the default material; unused materials found and cleaned up; the lobes; instructions and the fixed programs, with the same in Rust; alpha and cut-outs as a small program of their own, so a shadow ray never waits; what one-sided and thin mean. Test 7 first.

*Passes if* every lobe keeps its energy in a white room (no light made or lost beyond a named limit); every Principled socket and every OpenPBR input has a picture against a reference; card and Rust agree on chance materials; an old scene opens with the default look of the old app on every object and with the looks its `look_*` nodes and its shapes' `Material` changes name, as far as piece 6 has brought the node; what the old app's strength table and smart materials said (`field_material`, stage 4) stays in the file untouched; a material saved now still opens when finishes and layers are drawn (a file with all four parts is in the test); no material, however wrong, makes a long work or loses the card.

### 6. Material nodes and pictures

*A person can* build a material from nodes, with pictures, and every node Cycles has gives its answer here or says in words why not.

The nodes are built: [DESIGN.md](DESIGN.md), *Materials by nodes*. The fields for ramps and curves, saved colors and the eyedropper are built. Still to come, once the view is the engine: the small preview, the views of one input and of impossible values, a studio light of the view's own, and a word about pictures that are too small.

The old app's 27 `look_*` types are node types here. Most are one of Blender's under another name. Four are not, and are built as what they were in the old app: `look_cel` (shading in steps), `look_lines` (drawn outlines, from the ids, depth and facing the engine gives out), `look_room` (a room that is only painted behind a window) and `look_seen` (which kinds of ray see a thing). Saved colors and the eyedropper anywhere on the screen come here too.

*Passes if* each node type's answers match a table made from Blender's by script, with every difference in the list of differences that stage 2 began; each `look_*` type also matches answers taken from the old app, made the way `tests/old-app` makes its others; normal maps of both hands and the same tangents as the bakers; a missing picture shows the missing color and is listed.

### 7. Swatches

*A person can* get the same picture sooner.

Tests 4 and 7 first. The table, its key, sizes by the ray's width, looks and shares, filling by material, the check against the full material, forgetting, memory shown.

*Passes if* with swatches off the picture is the same within grain; a final gives the same bits whether the table was empty or full before it; an edit drops only the swatches it touched; a full table never gives a wrong swatch; turning a quarter circle in a second in a big room leaves under 1 hit in 100 without a place; memory stays under its limit; on the owner's PC, with leave, the numbers of test 4, and the owner's answer to its pairs before the camera's hits use them in finals.

### 8. Which lamp to ask

*A person can* light a scene with thousands of lamps, glowing shapes and signs, moving and flickering, and none is forgotten.

The list, the tree and its refit, the table of what arrived, links, how each kind of lamp is asked (point, spot, sun, area in its forms, a sky picture), the sky as a lamp, lamps touching or inside what they light, zero and huge ones. Glowing meshes come through piece 26's triangles and glowing recipes through their cells. Leads to try here: one thick ray that proves a ball lamp wholly seen or hidden (it paid only in a run of its own), and a tree that holds only each house's sum for lit windows.

*Passes if* against a reference: 200 glowing recipes of odd form are within 1.5 times the grain of the same as meshes; behind the keyhole, equal samples give less grain than asking every lamp alike; a lamp switched on shows in the next picture; links hold on bounced paths; on the owner's PC, with leave, the hall of 2,000 lamps at 4K.

It comes in steps, as other pieces wait for the first. **Built:** the list, the tree, and how a point, a spot, a sun and an area lamp in its forms are asked; zero and huge ones, and lamps touching or around what they light (E-032 but for the flag on a lamp inside a solid, which needs the scene's lamps of piece 9; E-033, L-027). Held to the same worked out by hand: 19 lamps each alone, and 1,500 of all kinds with three suns.
Lamps are seen in mirrors, through glass and by the camera. **Still to come here:** links; glowing meshes and recipes as lamps; the table of what arrived; a change of lamps alone without making the shapes ready again; lamps other than suns in what a material asks of them (cel shading, Light Info), which comes with the scene's lamps of piece 9. The tree is built by the processor and not, as planned, on the card, and built anew instead of refitted: 3,000 lamps take 18 ms in a build that is not made quick. If glowing recipes with millions of cells need more, the plan's way is open.

### 9. Lamps and sky

*A person can* add every kind of lamp Blender has, type it from a data sheet in real units, and set sun, sky and a sky picture.

Lamps and the world as things of the scene with all of Blender's settings and names; units as typed; gels, patterns, IES files that travel with the scene, barn doors, flags and bounce cards; the sun by time and place; a sky picture turned in the view; background apart from light. Aiming by result, rigs and light from a photo are stage 4.

The old app's 15 commands for lights and world work. A missing sky picture or IES file is loud and listed, and lamps are in the scene's counts.

*Passes if* a table lists Blender's light and world settings and each has its control and its picture against a reference; a lamp typed in lumens, candela or lux lights a gray card as its numbers say. (Lamps of scenes from the old app are left out: only one of its scenes matters, and that is lit anew by hand.)

It comes in steps. **Built:** a light of each type that one adds, moves, aims and changes, with color, temperature, power, exposure, size, cone and spread, and the engine shines them ([DESIGN.md](DESIGN.md), *Lights*). Its strength can be typed in lumens, candela, nits or lux, its shadow can be left out, and one says whether the camera sees it and how much it gives to what scatters, shines and lets light through. The world is there as a sky: clear, with its sun by angles or by time and place, an HDRI or one color, turned by its object, with a background apart from it. In front of a light stand gels, eleven patterns or a picture, IES files and barn doors, and around it flags, nets, diffusion and bounce cards. **Still to come, in this order:** IES files drawn as their shape (L-021); then of the sky: its sun taken out of an HDRI (R-052), a picture laid on the ground (R-053), its bright spot placed by a click (R-048), strength in lux (R-055), and the sky in what materials ask of lamps.

### 10. Huge scenes

*A person can* render a town that does not fit on the card, with mirrors and shadows right, and fly through it.

Loading by hits; many pages and our walk between them, pages made and dropped as the camera flies; ids beyond 16 million; the level of an area picked once for a picture; the final's count of coarse hits; parts for what doesn't fit; both budgets, and the card's memory in the scene's counts; values of single copies reaching materials; pictures loaded by need (piece 6 reads them, this piece decides which are in memory); what stage 2's levels keep, and their hems. Test 9 first. Its pull request gives the counts for the town and the valley: pages at once, placed things in the fullest, and the time to make one.

*Passes if* with 256 MB on the card the picture at rest is the same as without a limit; a final never ends with a coarse hit, and says so when it can't end; a hidden or far thing still throws its shadow and shows in a mirror; editing something not loaded, and editing while a final runs, both work; another program that fills the card costs detail, not the session; a ray through 64 pages ends in its works like any other; no shadow or dark line where two levels meet. On the owner's PC, with leave, test 9's numbers.

It comes in steps, plain views first. **Built:** pages that stand in a space of their own, and crowds of copies that are made ready once ([DESIGN.md](DESIGN.md), *The views and the engine*). And patches of large geometry, picked by the eye, made ready beside the pictures and swapped in, so that a plain view needs stage 2's `Viewer` no longer for them. **Next:** the pictures of AI programs by the engine, and once bevels are quick there stage 2's drawing goes. Then the same for what follows light.

### 11. Meshes, points, scans, stand-ins

*A person can* render what was brought in or sculpted beside recipes, cut into it, and never see a stand-in.

Meshes in full: open and broken ones, their own materials, bending; points as real things with a look; curved sheets that agree at their borders; displacement on recipes and on meshes; characters that bend, refitted; a stand-in only with a measured error, dropped at once when its shape changes; the rows of *Which shape is drawn how* that name this piece. With the last of them the mesh route of stage 2 goes (`view/surfaces.rs`, the choice in `view/making.rs`). A lead for noise on recipes: small blocks of distances, with what the camera sees polished against the exact recipe.

*Built so far:* **smooth surfaces are steps of the recipe.** A surface is cut into parts that are one formula each, and those are halved until each is bent by less than a quarter of its length: a sheet. So the nearest place on a sheet is found in a few goes from its middle (`Sheet` in field/src/nurbs.rs, `to_smooth` in recipe.slang), and the gauge and the card go the same way. Up to 16 neighbors are one step, with a ball around each and how flat it is, so only two or three are looked at closely, and the one that was the nearest at the last place of a ray is tried first. Of a surface that is solid only the nearest sheet knows what is inside: they are joined by the seam `NEAREST`, the smallest value on either side of 0, and at an edge between two the one that looks more toward the place. A thin surface is a plain union of its sheets. The cells of a shape look at all sheets of a surface together, first by their balls.

**Distances in tiles are a step too,** for filters and sculpts alike (`TILES`). The tiles go to the card in 1 KB each, 2 with weights, behind a tree of boxes 4 to a side that finds the tile of a place, or says how far the nearest is (field/src/tiles/on_card.rs). Where tiles begin and end the value may jump, so a ray goes right to each such place and looks again there. Between corners the value goes straight, as in the gauge; which way the surface faces is read from a curve past the corners, or the light would show each cell.

*Measured* on an RTX 4080 with 40 rings at 3840 x 2160, million paths a second: exact ones 162, from tiles 66, smooth surfaces by their steps 24 (12 before what is near enough was told from afar), and laid out in tiles 72, with a cut in them 65. The longest work is 10 ms for all that comes from tiles. Code for laid out ones costs plain tiles 4 in 100: more is kept aside at each look, and no simple cure was seen. Renders still take the steps of smooth surfaces, so a final is exact and slow there; quicker steps are open.

**What a material moves** is moved for real, a mesh by finer faces, our own shape by tiles (DESIGN.md, "Our own shapes move without faces"). Points with a radius are balls, and each face of a mesh can name its own material.

A changed shape is still sent whole: to send only the tiles that changed comes with sculpting. Next is what is brought in.

A bar along a curve has steps for up to 4,096 parts of the curve: with more than 256 there is a ball around each 16 of them, so only the near ones are looked at. What is too much for steps (more than 4 bends inside each other, 12 values kept aside, 65,536 steps, a picture of more than 4 million dots, more than about 260,000 tiles, or half as many with weights, as of a very finely sculpted thing) is distances in tiles alone, a coarse filled block with fine ones at the surface (`alone` in view/src/moved/shapes.rs). So the engine draws no shape of ours from a mesh any more.

*Passes if* stray hits on the rough rock are under 5 in 10,000; a mesh with holes and slivers renders without cleaning; no dark specks or leaks where two forms meet; a stand-in is only used in finals after the owner's pairs.

### 12. Forests and valleys

*A person can* fly through a jungle river and an open valley in the view and render them, with far trees that look like trees.

Leaves as cut-outs and as real shapes; the far average with its spread and its covering by direction; plants in wind grouped by area; the two test scenes, made by code.

*Passes if,* against the small forest rendered with no level of detail: the valley's brightness from far is within 2 in 100 and steady in motion; the light on the ground under the canopy is within 5 in 100 in every tile; so is the shadow that far trees throw on open ground; far trees in a mirror pass piece 2's limit for a shortcut. On the owner's PC, with leave and with the limits of *Tests first*: river and valley hold 60 pictures a second in the moving view at 3840 x 2160 with materials on, or the way out for leaf shadows is on and marked and the number without it is in the pull request; twice the plants costs detail and never the card. The samples of far trees and grass are sent; the piece does not wait for the answer, which is asked at the stage's end.

**Built: the two woods.** *File > Forest* opens a river through a jungle or an open valley, 40 to 1,000 m across, or with twice as many plants, and with a camera in it. Everything in them is nodes, and every leaf is real triangles; the leaflets of ferns are cut out by a formula. 1,000 m of valley have 980,000 plants, and 1,960,000 at twice as many. `orrastra-picture woods.orrastra --flight --measure report.txt` flies through a scene in light and says how soon each picture came.

**Every leaf stays.** On an RTX 4090 taking leaves away far off saved less than 1 ms of a picture, in both woods and at both sizes, so nothing stands in for a far plant: what the checks above compare is one and the same picture. Tried and not good enough besides: of four far leaves one left, four times as large. Even at the same covering from every side, far tree tops came out up to 12 in 100 too bright. Probably one large leaf doesn't shade itself as four small ones shade each other; that isn't proven.

**Built: no jerks on a long flight.** The card counts from a place near the eye, and every 48 to 64 m from another one. That took 0.6 s with 980,000 plants, as the processor laid out everything anew. Now the card moves it all along itself (DESIGN.md, *The picture engine*).

**Built: holes cost next to nothing.** Six tenths of the river's picture on an RTX 4090 were the leaflets cut out of its ferns (52 ms at 1920 x 1080, 20 with whole ferns). Now rays go through such holes without a stop (DESIGN.md). That wasn't measured again on a real card.

**Put off until after stage 4**, as speed in the whole app is then looked at together: 60 pictures a second in the river and the valley. Measured on an RTX 4090 before the cure of the holes: valley 59 ms at 3840 x 2160 and 16 at 1920 x 1080, river 165 and 52; with one bounce in place of twelve the river takes 23.

**Still to come:** plants in wind; maps of holes for alpha that comes from a picture, as bought plants have it; the samples of far trees and grass.

### 13. Glass and liquids

*A person can* render a glass of water with ice, from outside and from inside.

Ranks and the list of what a path is inside; shadows through glass; the bright patterns glass throws, for chosen lamps and things; splitting of colors; deep glass that is not black; clear film.

*Passes if* the glass of water matches a reference; the old app's absorption keeps its color; a camera inside water starts right without a ray.

**Built: glass in glass.** A glass of water with ice, as three things that reach into each other, looks as in Cycles, where each surface between two of them had to be made by hand (`tests/glass`): squares of 4 by 4 pixels differ by 0.03 of white at most, and by 0.06 where light goes round in the glass for more than 60 bounces. That holds from outside and from in the water, and for an empty glass. 20 stacks of plates let through what the formulas say. *Priority* on a material chooses which one counts. A path that is in more than four clear things at once forgets the lowest, and the render says so. A mesh with several materials comes in one part for each, and a part has open sides, so it has no inside. And with a camera without perspective, or a near clip, what the rays begin in is asked at the camera itself for meshes and balls (our own shapes are asked ray by ray).

**Built: color by depth.** *Depth*, *Scatter* and *Scatter Anisotropy* under Transmission, in both models: tea, milk glass, ice with air in it. What is left after so many meters is as the formula says it, which is the old app's as well (K-003). Light that is only scattered keeps within 1.5 % of its strength. The nodes of Principled don't have the three settings yet, and a lamp inside of a drink shines through it as if it was clear.

**Built: shadows through glass.** *Glass Shadow* on a material: bent light as in the world, light that goes straight through without grain, or none. Under a flat pane bent and straight light agree with the formula within 1.5 %, with and without color by depth.

**Built: bright patterns.** *Caustics* on a light and *Cast Caustics* on an object: glass, water and mirrors gather the light of chosen lights into sharp patterns with little grain, for small lamps and the sun too, also with a lens that blurs. They are as bright as what ordinary paths find in a much longer time: within 1 % in all for a ball, a round sheet and a sun. Patterns that are seen in a mirror or through glass still come the slow way.

**Built: rainbows.** *Dispersion Scale* and *Dispersion Abbe Number* under Transmission, in both models, off at first. Behind a prism each channel ends where light of its color does by the law of Snell, and what is not split is white within 1 %. It works in bright patterns too. The nodes of Principled don't have the two settings yet.

**Built: deep glass says when it is too dark.** A render whose light ran out of bounces inside of glass or water says so when it is done, and so does one with more than four clear things in one place. Holes and surfaces with nothing behind them never counted as bounces.

**Left for later:** clear film, glass that shows what is put behind a picture. No render can leave its background out yet (R-127), and that comes first: every file format, taking out grain and the view need to know of it. What moves in mirrors and behind glass is not told apart when grain is taken out over frames (N-032). What it costs on a real card is not measured.

### 14. Smoke, fire and fog

*A person can* render smoke and fire that light the scene, many at once, and fog with one dial.

*Passes if* a block of even smoke matches the formula; two overlapping ones match their sum; a fire lights a wall within grain of the same light as a lamp of its shape; smoke far from the middle of the scene looks the same.

It comes in steps. **Built: smoke.** *Add > Smoke* puts a cloud in the scene: a ball, a box or a plume, with its density, color, *Anisotropy* and how ragged it is, and its billows can rise and change ([DESIGN.md](DESIGN.md), *The picture engine*). It is lit by all lights and the sky, throws shadows, and lies in other smoke, in glass and around things.
What is left behind a block matches the formula within 0.4 % of the light, for one and for three that overlap, and so does its shadow. White smoke before a white sky can't be told from it within 2 %, however thick. Light that thin smoke scatters is as the formula says within 3 %, by both ways it comes. 100 km from the middle it looks the same. Solid and the first look of a rendered view show the box it is in, or nothing.
**Built: fire.** *Add > Fire* puts a flame in the scene that lights what is around it, with its temperature and strength. Plaster and rough metal beside one get the light of 1,728 small lamps that fill its place, and a fire nobody can look through that of a sheet where its side is, all within 2 %.
**Built: fog.** *Add > Fog* lays it over the whole scene, with one dial, its height, its color and *Anisotropy*. What is left behind it matches the formula within 0.8 % of the light, looked at from under, in and over it; so does the glow around a lamp, within 1 %.
**Not built:** smoke that moves while the shutter is open. Simulated smoke and files of it belong to stage 5. Nothing was timed on a real card yet.

### 15. Hair and curves

*A person can* render hair, fur and tubes, thinner than a pixel too, on every card.

*Passes if* a strand's width in the picture is right from a meter to under a pixel, without sparkle in motion; the three looks Blender offers are there.

It comes in steps. **Built:** strands of any thickness in the three shapes, *Set Curve Radius*, and *Curve Shape* in the render settings: [DESIGN.md](DESIGN.md), *The picture engine*. **Next:** how hair lets light through, after Principled Hair (Chiang and Huang), with melanin, and what a material can read of a hair.

### 16. Motion blur and the lens

*A person can* blur what moves, turns, bends or is being cut, and focus as with a camera.

Motion is written for everything that moves, and for what is seen in mirrors and through glass, since noise removal reads it. The ray hardware keeps one place for each placed thing, so a moving mesh gets a box around its whole movement and is asked a second time inside it at the path's time. That costs, and a forest in wind is all moving things: it is measured here before blur is on for plants.

*Passes if* a turning wheel, a moving cut and a bending shape match references of many single moments added up; a moving lamp's shadow blurs; points of a simulation that change in number still blur; the focus is a plane, and the view shows the same blur as the final.

It comes in steps. **Built:** *Motion Blur* in the render settings, off as before, with the length of the shutter, where it lies, a curve and a rolling shutter; a camera can have its own. Objects, lights with their shadows and the camera blur in finished pictures, by their keys, expressions, parents and constraints. Nothing smears over a cut, a jump, or something that appears ([DESIGN.md](DESIGN.md), *The picture engine*).
Held to 32 pictures of single moments added up, in both walks: a wheel, triangles, a line, a swinging lamp and a turning camera; and a whole render of a scene to 16 of a slowed down one. 
What nodes change in a shape blurs too: a cut that runs, a shape that bends, copies that move. It is made again at some moments (*Shape Steps*, 16 at first) and each is there for its share of the time, so a cut blurs in fine steps. The points of a simulation go by the speed they have, whether or not others come and go; one that doesn't say its speed stays sharp, and the render says so before it begins. Each object has a switch under Visibility.
The lens blurs what is not on its plane, in finished pictures and in a Rendered view through the camera, by F-Stop, focus, blades, rotation, curvature, ratio, squeeze and tilt. In the view *Depth of Field in View* leaves it out while one works, *Focus Peaking* marks what is sharp, and an active camera shows the edges of its plane. Held to 50 pinholes at places in the opening. Muting the step *Depth of Field* keeps its values.
**To come:** things that move blurred in the view too; *Bokeh Image*, *Cat's Eye* and the fringes of a lens, which are settings that do nothing yet. A moving view without grain while its lens blurs. On an RTX 4090 a 4K picture takes 1.85 times as long with motion blur, and without it no longer than before.

### 17. Under the surface, layers, finishes

*A person can* render wax, leaves and oiled wood with the light going in, and paint over primer over metal with a scratch through it.

Walks under the surface that stay inside thin and sharp shapes and inside their own object; what is on top apart from what is underneath; coats as shares; finishes; what a cut shows inside. Painting them by hand is stage 4. Skin is parked by the owner.

*Passes if* the wood board against the plan's reference keeps its moving shine; a walk never leaves through a neighbor; shares of coats are within 1 in 100 of a reference at every distance.

It comes in steps. **Built:** light that goes under the surface of wax, marble, milk and leaves, with *Radius*, *Scale* and *Anisotropy* in both models and in the *Subsurface* surface of the nodes: [DESIGN.md](DESIGN.md), *The picture engine*. Held to Cycles, to a plain walk through a plate, and to white wax in a white room, in which nobody must see it. Layers with a real thickness, coats as shares and finishes: paint on primer on metal with scratches as deep as they are, oil on wood, paint on a window that light comes through, steel that is brushed or polished. Held to shares of known stripes near and far, to Kubelka and Munk, and to white paint in a white room; the shine of wood moves under oil as it does without. **Next:** what a cut shows inside; several things that are one body.

### 18. Light groups and mixing

*A person can* change a group's brightness and color after the render, and it is the picture a new render would give.

Test 8 first. *Passes if* the layers add up to the picture; a lamp of strength zero has its layer; mixing never restarts a picture; memory is shown and held.

### 19. Finishing in parts

*A person can* set one noise limit and get a picture that is clean everywhere, sooner, with no corner left dark.

*Passes if* no spot is more than the limit from the reference, and behind the keyhole nothing is left more than one limit dark; a final reaches equal grain sooner than with one count for all, measured on four scenes; the render says where its time went and how noisy each part still is.

### 20. Saved and borrowed light

*A person can* get the same final sooner in rooms lit mostly by bounced light, and a smoother moving view.

Each helper is measured alone and gets in only if it pays: learned directions, a first guess that rays correct, borrowing in the view. Frames of a shot share only what aims (learned chances, the table of lamps), never light itself: the plan's "frames share what they measured" is kept that far, because light carried over is a picture that was not worked out. *Passes if* with each on, **every tile is within the grain of the reference** by piece 2's worst tile, with no allowance for a leak, and equal grain comes in 0.7 of the time or less; switched off and emptied, nothing of it is left in a picture.

### 21. Clean picture

*A person can* work in a moving view that is smooth, see the raw picture with one key, and render an animation that does not flicker.

The slot; Open Image Denoise 2.5 behind it; our own reuse of earlier frames; raw wins at rest; finals over neighboring frames, never across a cut, raw and guides always kept. Test 6 first.

*Passes if* switched off gives the raw picture bit for bit; cleaning never slows the adding up, and no picture goes through main memory on its way to it; depth, ids and the like are never cleaned; a big still has no seams; where no motion is known nothing is borrowed; a moving final of the hall is under the flicker limit of piece 2. Test 6's pairs are sent; until the owner has answered, raw wins at rest and finals are cleaned last and little. The clip with hair and smoke is shown at the stage's end (piece 28).

*So far* (DESIGN.md, "Taking out grain"): finished renders, and animations that don't flicker. Intel's own library would run through CUDA beside Vulkan and bring a part for each maker's cards, so only its network is taken (Apache 2.0) and run by programs of ours. On our own pictures at 320 x 240, as sRGB from 0 to 1: a room at 16 samples is off by 0.0036 on average, where the plain mean is off by 0.0364, and by 0.0084 at 256 samples. A cube with a fine scratch is the other way round: at 256 samples the plain mean is right and the network off by 0.0088 at its worst hundredth.
So the plain mean comes back pixel by pixel as its grain goes, which brought that to 0.0008, the same as plain. At under about 100 pixels across the network leaves grain that it takes out of the same picture when it is larger; Intel's program does too.
Facing and color are the mean of up to 16 samples. In a test room full of fine patterns, 320 x 180 at 16 samples, that halved the error against 512 samples: 0.0105, where one sample gave 0.0197 and the plain mean 0.0219. In the same room without patterns it is 0.0064 against 0.0066, and edges in the shade are straight that were ragged.
Going by the frames beside each leaves about a third of the flicker, measured against 128 samples in a small hall, 192 x 108 at 16 samples: 0.0117 of 0.0352 when nothing moves, 0.0135 of 0.0359 when the camera, a block and a lamp do, 0.0220 of 0.0368 with a fast camera, and half with a lamp that swings 30 cm a frame, which leaves no trails. Single pictures get nearer to the truth as well (0.0293 against 0.0376 by FLIP).
On an RTX 4080, in a scene full of fine patterns with camera and block moving, it is 30 % less, without trails. Reflections on a glossy ball gain nothing, as they take nothing from other frames while they move, and fine patterns gain less than plain walls. At 4K it costs about 0.4 s a frame on top of 3.6, 4.0 GB of main memory and nothing on the card.
The moving view, by our own reuse of earlier pictures. Against 128 samples at 160 x 100, in steps of a screen's 8 bits: a yard in the sun is off by 9.9 with its grain and 4.0 without after eight pictures, a closed room lit by one panel by 142 and 27. The same view at rest ends bit for bit as it does without. On an RTX 4080 at 4K it takes 3.3 ms a picture while only the eye moves and 4.2 when something else does too, no single work over 2.5, and 664 MB.
*Left:* reflections on shiny things, which have to be looked for where what they show went; the hall against the flicker limit; facing and color of what is seen in mirrors and through glass; shapes that bend take nothing from the frames beside them yet; cleaning a folder that is rendered; each lamp group by itself. For the moving view: reflections, which keep more grain and are soft; a network with memory (version 3 of the same library, whose weights are out, or NVIDIA's `vk_oidn` as a model for speed) only if the owner finds our own way too soft.

### 22. Light to screen

*A person can* see dark fog without steps, use an HDR screen, read a pixel's true value, and pick the step from light to screen.

*Passes if* an old scene keeps its look after our own view is improved; a dark ramp shows no steps on an 8-bit screen; moving the window to another screen is right at once; the same light gives the same numbers on the screen and in a saved picture (the view against a final is piece 24's check).

### 23. A render from start to file

*A person can* render a still or an animation, keep working, stop, go on after a crash, and find every frame where it should be.

How it is built is in [DESIGN.md](DESIGN.md), *Renders into files*. The old app's `render_final`, `render_takes` and its commands for render settings work.

*Passes if* killing the render at 10 chance moments loses at most one minute at the start and 5 minutes after it (longer where a save is over 2 GB, see below), and the time of one save on top when the kill falls into one, and the picture is the same as without; a lost card loses under half a minute; a still of an hour saves no more than 12 times and writes no more than 24 GB, never has more than two files of sums on the disk, and says in the log how much it wrote; closing or killing the window leaves the render running, and the next start finds it; a scene edited during a render gives the picture of the scene as it was; a frame whose simulation is still coming is waited for and never rendered early; on the owner's PC, with leave, a still's first pixels come within 2 s on the hall; writing never stops tracing; a full disk loses nothing; an animation of 100 frames has 100 right files.

*How 24 GB an hour and 5 minutes go together.* At 3840 x 2160 a save is up to 2 GB: 12 an hour are 24 GB. A larger one, as with groups of lamps, comes less often, so the drive never gets more: with 5.2 GB every 13 minutes, and a crash costs up to that. The two files together take twice the size of one save. Because they take turns, a tile that is finished is written once more into the other file and then never again.

*Left to others or to a second half:* the picture of the view as it stands (*Save the View's Picture*) comes with piece 4, when the view is the engine's; a window that shows a render come, and more layers, with 24; groups of lamps with 18.

*Second half:* a video of the frames, made after a render or later, and words burned into the picture. *Passes if* every codec gives the colors and the number of pictures it was given; the sound begins with the scene's first frame, whichever frames are rendered; FFmpeg ended by force, a broken picture or a full drive leaves the pictures and an older video as they were.

### 24. Render window, passes, compare

*A person can* see a render come, keep earlier ones in slots, compare two, and get the passes a compositor needs.

*Passes if* the passes add up to the picture; a saved picture looks like the view, and looking through a camera shows what a final of it shows; ids are exact at edges; a holdout and a shadow catcher match references; a slot says how it was made.

*First half:* the window, the slots and comparing ([DESIGN.md](DESIGN.md), *Renders into files*). *Second half:* the passes, holdout and shadow catcher, and the check that looking through a camera shows what a final of it shows.

### 25. Materials in and out of files

*A person can* bring in a glTF or USD material with coat, glass and sheen, send one out, and be told what was lost.

*Passes if* the Khronos sample materials match their reference pictures; an unknown material stays in the file as it came.

*So far* (DESIGN.md, "Model files"): glTF comes in, with its model or without. Ten of Khronos' sample models rendered and laid beside their pictures, by eye and under another light: coat, sheen, shine, film, glass thin and thick, brushed metal by number and by picture, unlit. Known to differ: light through leaves has no color of its own. Color that deepens with thickness, scattering and rainbows go in and out as well, where a file gives one number for all of the glass. How far light goes under wax, marble and skin goes in and out by MaterialX and USD; glTF has no words for it. glTF goes out too, with a list of what stays behind and nodes worked out into pictures: Khronos' validator finds nothing wrong with the 47 materials of twelve of their samples, and their colors, roughness, metal and glow are the numbers of the originals, where sizes let them be compared. Not the same: strongly brushed metal comes back with a roughness up to 0.1 apart, since Blender's two numbers reach only ten times as rough one way as the other, and steep bumps with a strength below 1 are flatter in places, as in Blender. Pictures worked out for an object's own UV map, with its seams padded, wait for the export of models (after launch). MaterialX comes in and goes out: all sample files of the standard that have materials, each kind of node compared with MaterialX's own shaders; what goes out passes its checker, and the pictures of four samples were compared dot by dot with its shaders. A length with a unit is read in meters. USD comes in and goes out: the 503 materials in the sample files of the USD working group are read as Pixar's own USD reads them, and its checks find nothing wrong in what goes out. A length far too large or small for the object is named (K-129). Left for after launch: seam padding and pictures by the object's own UV map (K-127).

### 26. Plain geometry

*A person can* see in the engine's picture everything stage 2's view draws that is not a recipe: meshes, dots, lines and curves, copies, and big geometry in levels.

Triangles as they come, with one plain material each; dots and lines as thin round segments; copies as placed things, in one page; stage 2's levels as they are, their hems met by camera rays only. This is the least that lets piece 4 take the old drawing away. Pieces 11 and 15 make these things full (their own materials, bending, hair), and 10 the many pages.

*Passes if* for each kind, the engine's picture of stage 2's test scenes shows the same things in the same places as stage 2's view (ids pixel by pixel, but for edges); a million copies are drawn; no hem throws a shadow.

### 27. Cameras

*A person can* add a camera, look through it, set lens, sensor, focus and size by number, save views, and cut between cameras in time.

The camera as a record of the scene (*What the scene must say from the start*); the old app's 10 `camera_*` node types and 14 camera commands, with answers from the old app as `tests/old-app` has them for others; the panel with each setting as a number. Focus and blur are drawn by piece 16; tools by hand around the camera are stage 4 (*Checklists*).

*Passes if* each node type and command gives the old app's answer or is in the list of differences; an old scene's cameras open with their numbers; a change of the picture's size never crops what the fit says to keep; a grid of points in space lands on the pixels the old app's camera puts it on. That looking through a camera shows what a final of it shows is checked by piece 24, when the view and the render are both there.

### 28. Against the old app, and the long runs

*A person can* read, in one table, how long the old app and Orrastra take for the same picture at equal grain, and what the engine needs for a very large scene.

This piece owns the checks that end the stage.
- **Finals against the old app.** The scenes: the hall written by script as a scene of the old app, with materials and lamps both can draw, and those of the nine old finals whose nodes work out. Both apps render them on the owner's PC in the same hour, the old one by its own command line, with leave; equal grain means each against its own very long render, by piece 2's measures. The thread that builds this piece measures. A first reading on the hall is taken as soon as 7, 8, 9 and 23 are in, so that a miss is known early; the old finals follow when 6 and 27 are in.
- **The owner's whole large scene, with memory measured** (the plan's second step, before the town). On the owner's PC only, with leave. Nothing of it comes here: the report gives times, memory on both sides, and counts of what did not work out, never names or pictures.
- **The long runs:** an hour of render beside the window, a night's animation of the town, each with the log's table.
- **The owner's answers** that pieces sent samples for and did not wait on (far trees and grass, noise removal, flicker with hair and smoke), asked together.

*Passes if* the table is in the shared files with both readings and the log of each run, the comparison scene and its script are in `tests/old-app/finals`, and every sample has its answer or is listed as still off in finals.

## What this stage settles of DECISIONS.md

Open there today, and not to be settled by accident: *Is a shape drawn straight from its recipe?* (3, after test 2); *The view's work for the card* (1 and 4); *How "the same" is judged for pictures against the old app's* (2); *A picture of a million copies* (10); *A window beside the main one has a card of its own* (1 says whether two windows share one engine); *All images stay in Vulkan's GENERAL layout*, whose cost on a real card was left to this stage (1 measures it); *Programs for the card are made when the window opens* (1, with its order and its cold limit).

**Two ideas of the plan that are not kept as written.** *Frames of a shot share what they measured:* only what aims (piece 20). *Keep the engine able to run backward:* not as a property of every stage. The research found that working backward through the code misses how a shadow's edge moves; what fitting lamps needs from the start is renders that repeat bit for bit and a layer for each lamp, and both are here.

## What could prove this wrong

| If | Then |
| --- | --- |
| A program for each bounce still can't keep a work under 4 ms (piece 1) | The bounce is cut in two, find and shade; test 3 gave that 0.72 to 0.80 of the paths |
| Recipes in ray hardware stay too slow (test 2) | Triangles that keep edges for shapes at rest, raced against curved sheets; the recipe stays for edits and for what the camera sees until the owner can't tell |
| Paths through the first hit are slower than stage 2's drawing | The camera's hit comes from drawing the boxes; everything after it stays |
| Walking from page to page still costs more than 1.2 times one page with one box a shape (piece 10) | Larger pages, made over several works; many pages only where a scene has more than 16.7 million placed things |
| Whole-number sums with atomic adds slow the adding stage | Samples are added tile by tile in the order of their numbers; the bits stay the same |
| A final beside the open view has too little of the card | The view drops to its coarsest levels while a final runs, and says so; one click pauses it |
| Short works can't keep the window smooth (test 5) | The render rests while a hand moves, and says so |
| Swatches flicker or don't fit at 4K (test 4) | Swatches for bounces only, or only for costly materials |
| Loading by hits can't keep up | A bigger base that is always loaded; finals in parts |
| Open Image Denoise can't ship or is too slow at 4K | Our own reuse of frames first, our own network sooner |
| Leaves don't hold 60 with the engine's own shadows | Coarser shadows for leaves in the moving view only, marked; the picture at rest is unchanged |
| The software driver is too slow for the picture checks | Smaller pictures, fewer paths; never a skipped check |

## Looked at (December 30 and 31, 2026)

The sources, with what was read at the source and what only in a summary, are in the findings files. What shaped this file most:

- NVIDIA's RTXDI, NRD, SHaRC, RTXPT, DLSS and neural textures can't go into a GPL program (their licence, clause 4e; not a lawyer's reading). We write our own from the papers.
- Open Image Denoise 2.5 is free and works on one picture at a time; on NVIDIA cards it runs through CUDA beside our Vulkan and can share pictures with it. Its version 3 alpha has memory over time but ran only on Intel's cards when read. A free Vulkan version of its newer network was reported in December 2026 (press only, measured by nobody here): a lead for piece 21.
- Zhou and others, "Appearance-Preserving Scene Aggregation" (ACM TOG, 2025): what an average of far things gets wrong, named by the second review; not read here beyond its summary.
- Vulkan's own limits: two levels and 16.7 million placed things in one top structure, and a ray query's state can't leave the run of its program.
- Lipschitz pruning (2025) and Fidget (free) for recipes on the card; hit-based loading as in NVIDIA's free Vulkan samples; Cycles' source for settings, the light tree, adaptive sampling and what it lacks (ranks for glass, glowing smoke in the tree, layers that are cleaned).
- Our own tests on the 4090: the copy back in shape preparation; the lamp proof and the never-stored town; leaves at 4K. All in throwaway programs, none in the app.
- Not checked by a second reader: speeds from papers and makers, often on other cards and at 1080p. Each is measured here before anything is built on it.
