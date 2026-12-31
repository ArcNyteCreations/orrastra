# Stage 3, the picture engine: design and split

What stage 3 builds, how, in which pieces, and how we know each is done. [DESIGN.md](DESIGN.md) says how things are now. A piece that is
finished moves its part of this file there, shortened to what is true, and takes it out here. When the stage is over this file goes.

Nothing of this is built yet. Building starts when the foundation's last pieces and its clean-up pass are merged; piece 0 does not wait for that.

The stage passes when (the plan, section 7, and what the owner said since):

1. the owner can't tell a shortcut from the full version, in blind pairs
2. finals beat the old app's time at equal grain on the same PC
3. in a heavy render the card is kept busy, and the performance log shows it, from the first test build on
4. forests, jungles and open valleys are test scenes beside the hall and the town, and everything holds at 3840 x 2160

**How point 1 is judged while nobody tries the build.** The owner wants to try the program after stage 4 (December 31, 2026). So looks are judged from samples shown in chat, and work goes on meanwhile.
A shortcut that only the owner's eye can pass is built and measured, and **stays switched off in finals until the owner has answered**; the view may use it, marked. *Samples for the owner*, below, lists them.

**Where it comes from.** The research is in the project's shared files, `orrastra/picture-engine/`: five findings files, five checklists and `00-START-HERE.md`. Where that page and this file differ, this file is asked first and the
answer goes into both. Speeds named here are goals to measure against, taken from the research; none is a promise.

## The choices

### One engine, one path

- **There is one way to work out a picture.** One path loop, one way to read a material, one list of what gives light, one set of limits. The 3D view and a final differ only in a named list, the *quality block*: how many paths, the noise limit, the time limit, borrowed light, noise removal, how many pixels. A new setting that differs between the two is a new line in that list, or it is one value for both.
- **A view at rest is a final.** When camera and scene stop changing, the view drops everything borrowed and adds up the same samples a final would. Left alone it becomes the final of that frame, and a test compares the two.
- **Solid, clay and the like are the same engine** with a plain material and a studio light, and paths of one step. So there is no second drawing code to keep equal, and what stage 2 drew with (`view.slang`, the meshes that stood in for recipes, the 16 shifted pictures of `ViewPen`) goes in the piece that replaces it.
- **Render Image is the view's own picture carried on:** same scene on the card, the final's quality block, the output's size. So a still starts at once. **Animations, the queue and the command line run in a process of their own** (`orrastra-run`), the same engine without a window: it outlives the window, goes on after a crash, and takes its share of both budgets.
- **Never a picture that was not worked out:** no frames invented in between.

### Work for the card: small stages, short pieces

The old app's one big program used a fifth of the card (8 to 11 of 32 lanes busy, measured there). Its staged try did no better because a path carried 1.7 KB and the one huge shading program stayed. Both causes are designed out here.

- **Paths wait in queues, one for each stage.** Make paths; find the next box and step the recipe; fill missing swatches; shade (solid, clear, deep); shadow rays; a stretch of smoke; a walk under a surface; add to the picture. Each stage is a small program of its own, and takes the paths that wait for it, side by side.
- **Work of uneven length gets its own queue.** Our own test on the card: a lamp proof was 1.7 times quicker inside one program and 2.4 to 6.9 times with the unsure pixels in a pass of their own. Long marches, walks and missing swatches are such work.
- **A path is small:** columns, packed, under 200 bytes (2 million paths are 400 MB). A piece that needs more per path says why in its pull request.
- **Every loop has an end.** A path that reaches a loop's limit is kept and goes on in the next piece of work. Nothing a scene can hold makes one piece long.
- **Short pieces, and the card never empty.** The size of a piece comes from the measured time of its stage: under 4 ms while a hand is in the window, as DESIGN.md already says for all work. The render keeps the next pieces waiting on the card, so the card always has work and the painter still gets in between. Where the card offers a second queue the render uses it; whether that or one queue with short pieces keeps the window smoother is test 5.
- **Rays are asked from compute programs** (ray queries). Reordering by the driver is at most an extra on cards that do it; nothing needs it.
- **Programs are fixed.** No scene makes a program: materials, formulas and recipes are data that fixed programs read. So a new scene or material never waits for a compile. Test 7 measures what that costs; if it is too much, busy materials get a made program in the background, and both must give the same numbers.
- **The same numbers on every card:** random numbers come from the pixel, the sample and the seed (Owen-scrambled Sobol by hashing, blue noise across pixels for the first samples). A render done twice is the same picture, and fitting lamps to a photo (stage 4) needs that.
- **The engine has a thread of its own** that feeds the card and owns the engine's things there, as the painter owns the window's. DESIGN.md says today that everything on the card belongs to the painter; piece 1 changes that line. When the card is lost the painter brings a new one, and the engine makes its things again from the scene and the disk.
- **A final's sums come down from the card** at least every 10 seconds and are written beside the output, without stopping the tracing. A lost card, a crash or a power cut then costs seconds, and *Resume* is the same thing.

### Keep the card busy

The owner, December 30, 2026: the old app in a render used "maybe 10% of the CPU and 20% of the GPU". So:

- **Every stage is a named part of a `gpu::Work`, and every other long step is a job,** so the performance log sees all of it from the first test build. The log gets what a render adds: paths and samples each second, lanes busy in each stage where the card can tell, how full each queue was, and what the render waited for.
- **A long idle stretch in a heavy render is a fault.** *Passes if*, for every piece that renders: in its test scenes the card has our work on it at least 90% of the time, by our own clocks, and no second passes below half without the log naming why. The system's own load number only says that something ran, so paths each second count beside it.
- **Nothing waits for the card without need:** shapes are made ready on the card and never copied back (measured: copying back was 22.7 of 24.2 s); the next frame is made ready while this one is traced; saving, noise removal and reading back have their own line.
- **The processor's work is spread over all cores** where there is any: files, pictures, making shapes ready. A render whose only work is on the card leaves the processor idle, and the log says so.
- **Every speed trial on a PC** reports load of card and processor, memory on both, and what was waited for, each second, as stage 2's do.

### Shapes on the card

- **The recipe is drawn itself.** Space around a shape is cut into cells in two or three levels; each cell keeps the list of steps that matter there, of any length (the 128 steps of today go). Empty cells are not kept. A cell with a long list is cut again.
- **Made ready on the card, in slices, never copied back,** all shapes of a scene side by side. Until a shape is ready the picture shows the one before.
- **Boxes that hug the surface go into the card's ray hardware,** grouped in blocks, each a small structure of its own, so an edit rebuilds only its blocks. Which grouping is best (one box an object, a block, a cell) is test 2.
- **While a shape is dragged or cut it is one box whose cells are walked,** as the view does today: no structure is built inside a drag. It gets its tight boxes when it rests.
- **One way to ask what a ray meets, two bodies behind it:** the card's ray hardware, and our own tree of boxes walked in compute for cards without it. The code inside a box is the same in both, and both are tested on every change. The camera's first hit may come from drawing the boxes instead of rays where that is measured quicker (leaves, below); it has to be the same hit.
- **Numbers.** The scene is in 64 bits. On the card everything is 32 bits around a point near the camera that moves with it, and each shape is worked out in its own space. How far a ray starts off a surface, and when a march stops, come from the shape's size and the ray's width at that place, never from one fixed number.
- **The hit and its facing come from the same list of steps,** and at a crease from the step that owns the hit, never an average.
- **A formula or noise inside a shape** is a short list of instructions with bounds over a box (the design of Fidget, which is free), read by the same fixed programs.
- **What has no recipe** (scans, sculpting, results of simulations) is curved pieces that agree at the borders of their cells; where they miss the tolerance, that cell keeps distances. Meshes that are brought in stay triangles.
- **One form of an object in one picture.** Camera, shadow and mirror rays meet the same form, or a ray starts on one and lands above or below itself on the other.

### Huge scenes

- **Copies stay a tree** (town, block, house, board), as the scene keeps them, each placed piece with its lasting id. The card's ray hardware knows two levels, so the tree is flattened by area into pages; ids go beside, in our own tables, because the hardware's are 24 bits.
- **Loaded by what rays hit,** with the camera only as the first guess. A hit that was coarser than the ray asked for writes a wish; wishes are loaded coarse to fine; the coarsest level of everything is always there, so there is always something to draw. Random bounce rays write no wishes that would keep the far world loaded.
- **A final is not finished while it knows of a hit that was too coarse.** A sample that needed missing data is done again, never added. What doesn't fit at once is rendered in parts; if one thing alone can't fit, the render says so and stops.
- **One budget for the card,** from what the driver says is free (stage 2, piece 21). Going over means less detail in the view, never a crash. Cells are given up before boxes, boxes before recipes, the finest first, the coarsest never.
- **Far away, an average with its spread** stands for what is smaller than a pixel: color, facings, how much is covered from which side. Thinned-out pieces change the outline and the light.
- **Leads, to be measured before they are built on:** a town whose pieces are worked out from their place and never stored held on the 4090 (13 billion pieces, 26.5 ms a picture at 4K), but was never raced against a stored one in ray hardware.

### Forests and valleys

The owner, December 30, 2026: "There will be ALOT of deep forest and jungle scenes, as well as huge open valleys". A throwaway test on the 4090 held 60 pictures a second at 4K, just about, as a preview: a river with 3.4 billion leaves, a valley with 70 billion. What it showed is the start:

- **The limit was shadows and mirroring water, not the leaves in view.** So the engine's own shadow rays and the lamp choice are measured there first.
- **Near leaves are the card's own triangles; tiny far ones are drawn by a compute program** (it was quicker below a few pixels). Pictures of twigs on flat pieces looked worst close up and are not used.
- **Rebuilding the top of the ray structure for 5.8 million plants took 11 ms a picture.** So plants in wind are grouped by area, and only what moves visibly is refitted.
- **Far trees looked too bare and grass went soft in motion.** The far average above has to fix both, and the owner judges it.
- **A speed number counts only with materials on** (the owner's question on that test).

### Materials

The plan calls a material worked out once for a small patch a "material card". In the code a card is the graphics card ([WORDS.md](WORDS.md)), so here and in the code it is a **swatch** (the small square of a color field in `ui` is a color swatch, and stays one).

- **A material says which model it is** (Principled, OpenPBR, nodes) and keeps that model's own numbers and units. One is never turned into the other on opening. Underneath, one set of lobes serves both (OpenPBR's; Adobe's code for it is free and has a Slang form).
- **A material is data.** A list of instructions, read by a few fixed programs: solid, clear, deep, and one for nodes that send rays themselves (Bevel, Ambient Occlusion). The same list is worked out in Rust, and a test holds the two to each other.
- **A material is split in two.** What does not depend on the ray goes onto a swatch; what does (Fresnel, Layer Weight, Light Path, the camera) is worked out at each hit from it.
- **A swatch** is found by object, place in the object's own space at rest, size and facing; its key also has the material's version, the cell's version and the frame where time is read. A full key is kept: a swatch is never borrowed from another key. It holds no light. It has as many looks, each with its share, as its format says: a scratch and the paint beside it never average into a third metal.
- **Its size comes from the ray's width at the hit,** so a mirror or a lens asks for what it can resolve. Detail below that width is folded into the roughness and the shares (our own tests: one folded look was as good as 16 full ones; scratches need shares, not one roughness).
- **Never blended where the camera sees the surface.** Bounces may pick one neighbor by chance.
- **Missing swatches are filled in a pass of their own,** sorted by material. A swatch is checked against the full material on a sample of hits; one that doesn't fit is split, or that spot runs the full material. Old ones are forgotten by age, and new ones have a limit a picture.
- **Whether the camera's own hits use swatches is test 4** (4K, moving). Until the owner has seen its pairs, the camera's hits run the full material in finals.
- **Pictures** (textures) carry the name of their color space, are loaded by need like shapes, and are read at the level the ray's width asks for.

### Light

- **One list of everything that gives light:** lamps, the sky, glowing surfaces of meshes and of recipes, fire and glowing smoke. A recipe has no triangles and fire no surface, so both enter through something that can be asked like a lamp (swatches with their glow and area; a coarse grid for fire). The old app could not let a recipe glow onto others at all.
- **Which lamp to ask:** a tree over the list on the card, by power, place and facing. It is refitted every frame for what moved or flickered, and rebuilt on the card when the list changes. On top, a table for each region of which lamps really arrived, used only to set chances. Every lamp keeps a share, so none is ever dropped, and a lamp of zero strength still gets its layer.
- **Links** (which lamp lights and shadows what) are bits in the tree, for at least 128 sets, with room for more.
- **Saved light only aims.** In finals it sets chances, or gives a first guess that rays correct; it is never seen, so it can't make a picture coarser or leak. Borrowing samples from neighbors and earlier frames is for the moving view only, and marked there. Each such helper gets in only when it is measured to reach equal grain sooner.
- **Finishing in pieces.** Running sums for direct light, bounced light, through glass, under the surface and smoke, each with a second sum of half the samples. A piece is judged by its share of the error of the whole, after the step to the screen. A tile may stop only when every lamp that the tree says could matter has been hit and settled, or has been tried so often without a hit that what it could still add is under the limit.
- **Colors are three numbers;** a path turns to one wavelength only where something splits light.
- **Clamping is off in finals** unless switched on, and the render says how much light it took.

### Glass, smoke, hair, blur

- **Glass in glass:** each clear material has a rank and each path a short list of what it is inside, because with fields a drink reaches into its glass. A camera inside glass, water or smoke asks the field where it is.
- **Smoke and fire:** blocks with the most their density can be; unbiased steps through them; where two overlap they add; fire is in the light list.
- **Hair and curves** are our own segments with round ends, on every card.
- **Motion blur is our own:** every path has a time, boxes hold the whole movement over the shutter, and a shape is asked at the path's time. The makers' own extensions would leave other cards without.
- **Depth of field** is the path's own lens. A swatch's size follows the ray's width, not the pixel's.

### From light to the screen

- **Sums are 32-bit numbers with a point; a bad number is stopped where it starts** and never gets into a sum.
- **From the first piece the engine gives out** depth, facing, both albedos, roughness, motion, ids, a layer for each group of lamps, and the shift inside the pixel. Picking, outlines, noise removal and mixing all read them.
- **Noise removal is free software only** (the owner, December 30, 2026): no DLSS, not as an extra. One slot, "guides in, picture out", and the memory of earlier pictures is ours. Behind it, in order: Open Image Denoise 2.5; our own reuse of earlier frames; later a small network of our own, trained on our own renders, switched in only when the owner prefers it blind. **The plain average wins as soon as the view rests,** and a final keeps its raw picture and is cleaned last and little.
- **The moving view** works out a quarter of the pixels, shifted from picture to picture, and fills in from earlier ones. Marks, outlines, the grid and text are drawn at the full size after everything else and never get into that memory.
- **The view's picture has more than 8 bits,** and the screen's form is chosen: an HDR screen is used when it is there, and 8 bits get a dither.
- **The step from light to screen is data with a version.** The scene names it, so a better one never changes an old scene. Our own view (skin keeps its color, bright lamps roll off gently) is picked by the owner from samples; AgX, Standard and the others stay as choices.
- **A layer for each group of lamps** is raw light, as if the lamp were white at a known power: before clamping, noise removal and the step to the screen. So brightness and color can change after the render, exactly. In the view at most 16 groups are kept while the mixer is open; a final keeps them in main memory.

### What the scene must say from the start

Every later format has a step that converts (DESIGN.md, *Scene files*). What no step can add afterwards is what a file never knew, so these go in with the piece that first needs them:

- a material's model, with its own numbers and units; a lamp's numbers as they were typed, with their unit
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
| 2 | Recipes in ray hardware: 500 parts of 50 cuts each, with one box an object, a block, a cell; and our own walk without the hardware | 500 million mixed rays a second with the best; fails under 200. Own walk: a fifth of that | race triangles that keep edges against curved pieces; the owner compares blind | 3 |
| 3 | Small stages against one program, materials read from swatches | 1.2 times the paths a second, half the lanes busy in shading | one program, reordered where the card can | 1 |
| 5 | The window beside a heavy render: one queue with short pieces, and two queues | no gap over 33 ms, 99 of 100 under 17 ms, no lost card in an hour | shorter pieces; the render rests while a hand moves | 1 |
| 4 | Swatches at 4K with a moving camera: scratched paint, brushed steel, wood | twice as fast, under 3 GB, and the owner can't tell or see popping | full material where the camera looks, swatches for bounces | 7 |
| 7 | A material as data against a made program: plain, 60 nodes of rust, wood | data under 2 times slower for the whole picture | busy materials get a made program in the background | 5 |
| 6 | Scratches and thin cuts through noise removal | the owner can't tell from a very long render 1 s after stopping | raw sooner; our own network sooner | 21 |
| 8 | Mixing: one lamp down and one up 2 stops, cleaned before or after the sum | not told from a long render | warn past a limit | 18 |
| 9 | A town four times the card's memory, with mirrors | no gap over 50 ms, a final with no coarse hit | a bigger always-loaded base; finals in parts | 10 |

The numbers keep those of the research page. **1, 2, 3 and 5 come before piece 1;** their results are written into this file in one small change, with the same reviews as this one. The others run inside the piece they decide, before that piece builds on the answer.
On the same runs, as leads: the lamp proof with many lamps, and the never-stored town against a stored one.

## Samples for the owner

Looks are the owner's to judge (the plan, rule 9): numbers first, then blind. Pairs are shuffled, each is shown both ways around, some pairs are the same picture twice, and the answer is kept back until the owner has replied. Piece 2 builds the tool: it writes numbered pairs and short clips for the chat, at the same zoom and through the same step to the screen, with crops enlarged 3 times, and keeps the key apart. 15 right of 20 is past chance.

Everything shown is of scenes made for testing. A picture of a private scene is made on the owner's PC only, is shown only where the owner has allowed it, and never gets into this repo, a test, a log or a build.

| What is judged | Piece | Until the answer |
| --- | --- | --- |
| Swatches against the full material where the camera looks, still and moving | 7 | full material in finals |
| Far scratches and grain: a calm shine, or sparkles as in Blender | 7 | calm |
| A stand-in against the recipe, only if test 2 fails | 3, 11 | the recipe |
| Far leaves, fences and clutter: a steady average, or thin pieces that sparkle | 12 | average |
| Far trees and grass in the river and the valley | 12 | not passed |
| A town too big for the card, in the view: coarse for a moment with a sign, or wait | 10 | coarse with a sign; finals always wait |
| The moving view: borrowed and smooth, or grainy and honest | 4, 21 | smooth while moving, raw at rest, a key for raw |
| Scratches and thin cuts after noise removal | 21 | the plain average wins at rest |
| New materials behave like Principled or like OpenPBR | 5 | Principled; old scenes keep theirs either way |
| Clamping of sparkles in finals | 19 | off, one switch |
| Our own step from light to screen, against AgX, Standard and the others | 22 | Standard |
| Mixing lamps after the render against a new render | 18 | mixing warns past 2 stops |
| Flicker in a moving final with hair and smoke | 21 | more samples, no cleaning of that part |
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
| N Clean picture, color | N-012, N-068, N-071, N-072, N-079, N-088 to 1; N-089 to N-093 to 2; N-001 to N-006, N-008, N-009, N-023 to N-028, N-030, N-033 to N-035, N-037 to N-039, N-073 to N-076, N-080 to 4; N-077, N-081 to 10; N-029 to 18; N-007, N-011, N-036 to 19; N-013 to N-022, N-031, N-032, N-057 to N-067, N-069 to 21; N-040 to N-056 to 22; N-010, N-070, N-078, N-082 to N-087 to 23 |
| L Lighting tools | L-063 to 1; L-013 to 4; L-025, L-027, L-031 to 8; L-016 to L-021, L-023, L-024, L-026, L-042, L-043 to 9, and L-022 if stage 2 left it; L-028 to 14; L-032, L-033, L-035, L-037, L-040, L-064, L-065 to 18 |
| 08 Light, camera, rendering | R-177 to 1; R-034, R-037, R-038 to 8; R-002 to R-029, R-046 to R-055, R-186 to 9; R-176 to 14; R-069 to R-074, R-103 to R-105 to 16; R-035, R-036 to 18; R-128, R-129, R-132 to R-137 to 19; R-130, R-131 to 21; R-056 to R-060, R-170 to R-175, R-178, R-183, R-184 to 22; R-088, R-107 to R-121, R-153 to R-169, R-179, R-181, R-182 to 23; R-122 to R-127, R-138 to R-152, R-180, R-185 to 24 |
| 02 Selecting, undo, numbers | S-006, S-008, S-018, S-036, S-038, S-049, S-093 to 4; S-027 to 5; S-076 to 9 |
| 03 Files and scene list | F-028, F-088, F-156, F-157 to 23 |
| 04 View and window | V-031, V-032, V-036, V-060, V-061, V-064, V-065, V-075, V-077, V-078, V-183, V-196 to 4; V-120, V-121, V-182 to 6; V-194 to 22 |
| 05, 07, 10, 11, 12 | C-190 to C-192, P-174, W-086 to 4; P-175 to 5; T-175 to 16; W-059, W-064, W-138 to 10; W-057 to 11; X-080 to 24 |

A list that arrives or changes later gets its line here before the piece it falls to starts.

## The pieces

One pull request each. **One writer for each part of the code**; otherwise as many side by side as the table allows. A file outside one's own part gets only the lines that connect it. New crates are named here because each has a real edge; a piece that finds it doesn't need one leaves it out.

| | Piece | Own part | Needs |
| --- | --- | --- | --- |
| 0 | Tests on the 4090 | shared files, not this repo | |
| 1 | The base | new `render` (paths, queues, sums, random numbers); `gpu/card.rs`, `gpu/work.rs`; the log's new columns | 0 |
| 2 | Judging | `tests/pictures`, `ci`, new `render/judge` | 1 |
| 3 | Recipes in full | `field` (cells, `field.slang`), `render/shapes` | 1 |
| 4 | The view is the engine | `view`, `window/view_pen.rs`, `window/overlays.rs` | 3 |
| 5 | Surface models | new `material`; materials in `scene` | 1 |
| 6 | Material nodes and pictures | `material/nodes`, `material/pictures`; their node types | 5 |
| 7 | Swatches | `render/swatch` | 5 |
| 8 | Which lamp to ask | `render/lights` | 1 |
| 9 | Lamps and sky | lamps and world in `scene` and `core`; their panel in `window` | 1 |
| 10 | Huge scenes | `render/loaded`, `levels` | 3, and stage 2's piece 21 |
| 11 | Meshes, points, scans, stand-ins | `render/other` | 3, 5 |
| 12 | Forests and valleys | `render/leaves`; *File > Forest* | 10, 11 |
| 13 | Glass and liquids | `render/clear` | 3, 5 |
| 14 | Smoke, fire and fog | `render/smoke` | 5, 8 |
| 15 | Hair and curves | `render/hair` | 3, 5 |
| 16 | Motion blur and the lens | `render/time`, the camera's settings | 4, 11 |
| 17 | Under the surface, layers, finishes | `material/deep`, `material/layers` | 6, 7 |
| 18 | Light groups and mixing | `render/layers`, the mixer in `window` | 8 |
| 19 | Finishing in pieces | `render/finish` | 5, 8 |
| 20 | Saved and borrowed light | `render/aim` | 19 |
| 21 | Clean picture | new `denoise` | 4 |
| 22 | Light to screen | `gpu/screen.rs`, new `color` | 1 |
| 23 | A render from start to file | new `output`, `core/render.rs`, `orrastra-run` | 1 |
| 24 | Render window, passes, compare | `window/render.rs`, `render/passes` | 23 |
| 25 | Materials in and out of files | `material/files` | 6 |

Lists that many pieces add to (the stages and their queues, what the engine gives out for each pixel, node types, DECISIONS, WORDS, `about.toml`, the names of tools) have one entry a line, sorted.

**Order.** 0 first; its answers are written in here. Then 1 alone: it is the shared interface (what a ray meets, a stage and its queue, what a path carries, what is given out for a pixel, the quality block), and gets the core design review before anything is built on it. When 1 is in: 2, 3, 5, 8, 9, 22 and 23, side by side. Then, each as soon as what it needs is in: 4, 6, 7, 10, 11, 13, 14, 15, 18, 19, 21, 24; then 12, 16, 17, 20, 25. Then the clean-up pass.
The stage's two checks on the owner's PC (finals against the old app's, and the long runs) come with leave, at the end.

**Reviews.** Every piece: a fresh Opus session. Second review by Fable for all that touch the card, threads or saved files, which is every piece but 2, 9, 24 and 25; of those four, the parts that change a scene's file.

**Tests.** All checks on GitHub stay under 10 minutes together. Pictures in the checks are tiny (about 256 x 144), with a fixed seed, on the software driver, one for each behavior, compared with stored ones by FLIP; where a property says it, no stored picture is needed (noise removal off is the raw picture; a region is the same pixels as the whole; the layers add up to the picture; no bad number; the view at rest is the final). A piece that adds more than 30 seconds to a job makes something else quicker or splits the job. Long reference renders and everything about speed run by hand on a real card, at milestones, with leave.

**Test scenes,** all made by code, nothing private: the storage hall of stage 1; the town of stage 2; a bench of materials (scratched paint, brushed steel, wood, wax, a glass of water); a hall of 2,000 lamps, 500 of them moving or flickering; a lamp behind a keyhole; a river in a jungle and an open valley (*File > Forest*).

### 0. Tests on the 4090

See *Tests first*. *Passes if* tests 1, 2, 3 and 5 have run with their reports in the shared files, and this file says what each changed.

### 1. The base

*A person can* see the storage hall as a picture made of paths, grainy and getting cleaner, in a test window and from the command line, while the window keeps its pace.

Stages and queues; what a path carries; limits and going on; short pieces and the second way to the card; the engine's thread and what happens at a lost card; random numbers; sums that take no bad number; what is given out for each pixel; the quality block; the log's new columns. Shapes as stage 2 draws them (one box an object, up to 128 steps), one plain material, a sun and an even sky. The 3D view is not changed yet.

*Passes if* the same seed gives the same picture twice and on two drivers within the last digit; a scene made to have endless marches ends every piece of work in time; a card lost in the middle goes on from the last sums; on the owner's PC, with leave, the window's gaps stay as test 5 passed them for an hour beside the render, and the card is busy as *Keep the card busy* says, with the log's table in the pull request.

### 2. Judging

*A person can* make a very long reference render with one command, compare two pictures with numbers that see what eyes see, and get blind pairs to show.

FLIP for stills (mean, the 99th of 100 and the worst tile, because a lost scratch hardly moves a mean), error in light with the worst pixels named apart, a flicker measure for clips run by hand, the picture checks of the automatic build, and the tool for *Samples for the owner*.

*Passes if* two long renders of the same scene with different seeds differ less than any shortcut is allowed to; a picture with one scratch removed fails the check; a set of pairs can be made, answered and opened without the maker seeing the key before.

### 3. Recipes in full

*A person can* see every shape drawn from its recipe, with any number of steps, exact at any zoom and any distance from the middle of the scene, and cut or drag it without a wait.

Cells in levels with lists of any length; making ready on the card in slices; tight boxes in blocks; the two bodies; one box while dragged; joins that keep what both have (Intersect) and the rest of the joins; formulas and noise; the numbers. What the card can't draw as a recipe today no longer goes through a mesh: `view/surfaces.rs` and the choice in `view/making.rs` go.

*Passes if* thousands of chance shapes give the same hit on the card as the `Gauge` gives in Rust, within the tolerance, in both bodies; the painted bench looks the same at 0, 1 km and 100 km from the middle; a shape of 10,000 steps is drawn; on the owner's PC, with leave: the hall's shapes are ready in under 1 s, moving one cut in a part of 500 steps shows a right picture in 16 ms, and rays are as test 2 passed them.

### 4. The view is the engine

*A person can* work in the 3D view as before, in Solid and in the full picture, and what rests there is what a final will be.

The view asks the engine; fewer pixels and borrowed light while it moves, the plain sum at rest; what restarts a picture and what must not; picking, outlines, edges of a recipe, X-ray and marks from what the engine gives out, at the full size; a region; pausing. Stage 2's own drawing of shapes goes.

*Passes if* a view left at rest and a final of that frame agree within grain; exposure, the step to the screen, marks and the mix of lamps never restart a picture, and a changed lamp shows within a few pictures; a click picks exactly what is drawn; on the owner's PC, with leave, every case of the cutting trial at 3840 x 2160 is no slower in Solid than stage 2's view, and the full picture keeps the window's pace.

### 5. Surface models

*A person can* give an object a material of either model, and an old scene's materials look as they did.

Materials as records of the scene with their model; the lobes; instructions and the fixed programs, with the same in Rust; alpha and cut-outs as a small program of their own, so a shadow ray never waits; what one-sided and thin mean. Test 7 first.

*Passes if* every lobe keeps its energy in a white room (no light made or lost beyond a named limit); every Principled socket and every OpenPBR input has a picture against a reference; card and Rust agree on chance materials; an old scene's defaults are the old app's; no material, however wrong, makes a long piece of work or loses the card.

### 6. Material nodes and pictures

*A person can* build a material from nodes, with pictures, and every node Cycles has gives its answer here or says in words why not.

The node types as instructions; pictures with color space, alpha, tiles and sequences; normals, bump and displacement as a setting; color ramp and curve fields; the small preview and the views of one input.

*Passes if* each node type's answers match a table made from Blender's by script, with every difference in the list of differences that stage 2 began; normal maps of both hands and the same tangents as the bakers; a missing picture shows the missing color and is listed.

### 7. Swatches

*A person can* get the same picture sooner.

Tests 4 and 7 first. The table, its key, sizes by the ray's width, looks and shares, filling by material, the check against the full material, forgetting, memory shown.

*Passes if* with swatches off the picture is the same within grain; an edit drops only the swatches it touched; a full table never gives a wrong swatch; turning a quarter circle in a second in a big room leaves under 1 hit in 100 without a place; memory stays under its limit; on the owner's PC, with leave, the numbers of test 4, and the owner's answer to its pairs before the camera's hits use them in finals.

### 8. Which lamp to ask

*A person can* light a scene with thousands of lamps, glowing shapes and signs, moving and flickering, and none is forgotten.

The list, the tree and its refit, the table of what arrived, links, the sky as a lamp, lamps touching or inside what they light, zero and huge ones. Leads to try here: one thick ray that proves a ball lamp wholly seen or hidden (it paid only in a pass of its own), and a tree that holds only each house's sum for lit windows.

*Passes if* against a reference: 200 glowing recipes of odd form are within 1.5 times the grain of the same as meshes; the lamp behind the keyhole is never left more than one noise limit dark; a lamp switched on shows in the next picture; links hold on bounced paths; on the owner's PC, with leave, the hall of 2,000 lamps at 4K.

### 9. Lamps and sky

*A person can* add every kind of lamp Blender has, type it from a data sheet in real units, and set sun, sky and a sky picture.

Lamps and the world as things of the scene with all of Blender's settings and names; units as typed; gels, patterns, IES files that travel with the scene, barn doors, flags and bounce cards; the sun by time and place; a sky picture turned in the view; background apart from light. Aiming by result, rigs and light from a photo are stage 4.

*Passes if* a table lists Blender's light and world settings and each has its control and its picture against a reference; a lamp typed in lumens, candela or lux lights a gray card as its numbers say; an old scene's lamps open with the same numbers.

### 10. Huge scenes

*A person can* render a town that does not fit on the card, with mirrors and shadows right, and fly through it.

Loading by hits, the tree of copies in pages, ids beyond 16 million, the final's count of coarse hits, parts for what doesn't fit, both budgets, values of single copies reaching materials, pictures loaded by need. Test 9 first.

*Passes if* with 256 MB on the card the picture at rest is the same as without a limit; a final never ends with a coarse hit, and says so when it can't end; a hidden or far thing still throws its shadow and shows in a mirror; editing something not loaded, and editing while a final runs, both work; another program that fills the card costs detail, not the session; on the owner's PC, with leave, test 9's numbers.

### 11. Meshes, points, scans, stand-ins

*A person can* render what was brought in or sculpted beside recipes, cut into it, and never see a stand-in.

Triangles as they come, open and broken ones too; points; curved pieces that agree at their borders; displacement on recipes and on meshes; characters that bend, refitted; a stand-in only with a measured error, dropped at once when its shape changes. A lead for noise on recipes: small blocks of distances, with what the camera sees polished against the exact recipe.

*Passes if* stray hits on the rough rock are under 5 in 10,000; a mesh with holes and slivers renders without cleaning; no dark specks or leaks where two forms meet; a stand-in is only used in finals after the owner's pairs.

### 12. Forests and valleys

*A person can* fly through a jungle river and an open valley in the view and render them, with far trees that look like trees.

Leaves as cut-outs and as real pieces; the far average with its spread and its covering by direction; plants in wind grouped by area; the two test scenes, made by code.

*Passes if* against a reference the valley's brightness from far is within 2 in 100 and steady in motion; on the owner's PC, with leave and with the limits of *Tests first*: river and valley hold 60 pictures a second in the moving view at 3840 x 2160 with materials on, twice the plants costs detail and never the card; the owner's answer on far trees and grass.

### 13. Glass and liquids

*A person can* render a glass of water with ice, from outside and from inside.

Ranks and the list of what a path is inside; shadows through glass; the bright patterns glass throws, for chosen lamps and things; splitting of colors; deep glass that is not black; clear film.

*Passes if* the glass of water matches a reference; the old app's absorption keeps its color; a camera inside water starts right without a ray.

### 14. Smoke, fire and fog

*A person can* render smoke and fire that light the scene, many at once, and fog with one dial.

*Passes if* a block of even smoke matches the formula; two overlapping ones match their sum; a fire lights a wall within grain of the same light as a lamp of its shape; smoke far from the middle of the scene looks the same.

### 15. Hair and curves

*A person can* render hair, fur and tubes, thinner than a pixel too, on every card.

*Passes if* a strand's width in the picture is right from a meter to under a pixel, without sparkle in motion; the three looks Blender offers are there.

### 16. Motion blur and the lens

*A person can* blur what moves, turns, bends or is being cut, and focus as with a camera.

*Passes if* a turning wheel, a moving cut and a bending shape match references of many single moments added up; a moving lamp's shadow blurs; points of a simulation that change in number still blur; the focus is a plane, and the view shows the same blur as the final.

### 17. Under the surface, layers, finishes

*A person can* render wax, leaves and oiled wood with the light going in, and paint over primer over metal with a scratch through it.

Walks under the surface that stay inside thin and sharp shapes and inside their own object; what is on top apart from what is underneath; coats as shares; finishes; what a cut shows inside. Painting them by hand is stage 4. Skin is parked by the owner.

*Passes if* the wood board against the plan's reference keeps its moving shine; a walk never leaves through a neighbor; shares of coats are within 1 in 100 of a reference at every distance.

### 18. Light groups and mixing

*A person can* change a group's brightness and color after the render, and it is the picture a new render would give.

Test 8 first. *Passes if* the layers add up to the picture; a lamp of strength zero has its layer; mixing never restarts a picture; memory is shown and held.

### 19. Finishing in pieces

*A person can* set one noise limit and get a picture that is clean everywhere, sooner, with no corner left dark.

*Passes if* no spot is more than the limit from the reference, the keyhole included; a final reaches equal grain sooner than with one count for all, measured on four scenes; the render says where its time went and how noisy each piece still is.

### 20. Saved and borrowed light

*A person can* get the same final sooner in rooms lit mostly by bounced light, and a smoother moving view.

Each helper is measured alone and gets in only if it pays: learned directions, a first guess that rays correct, borrowing in the view. *Passes if* with each on, the mean stays within 1 in 200 of the reference and equal grain comes in 0.7 of the time or less; switched off and emptied, nothing of it is left in a picture.

### 21. Clean picture

*A person can* work in a moving view that is smooth, see the raw picture with one key, and render an animation that does not flicker.

The slot; Open Image Denoise 2.5 behind it (to check first: what its card parts need on a PC besides the driver, and that all of it may ship under `about.toml`); our own reuse of earlier frames; raw wins at rest; finals over neighboring frames, never across a cut, raw and guides always kept. Test 6 first.

*Passes if* switched off gives the raw picture bit for bit; cleaning never slows the adding up; depth, ids and the like are never cleaned; a big still has no seams; the owner sees no flicker in a moving final with hair and smoke; and the owner's answer to test 6.

### 22. Light to screen

*A person can* see dark fog without steps, use an HDR screen, read a pixel's true value, and pick the step from light to screen.

*Passes if* an old scene keeps its look after our own view is improved; a dark ramp shows no steps on an 8-bit screen; moving the window to another screen is right at once; a saved picture looks like the view.

### 23. A render from start to file

*A person can* render a still or an animation, keep working, stop, go on after a crash, and find every frame where it should be.

The render process; start, stop, pause, resume; a region; the queue and the command line; names, formats and layers (EXR by the free crate `exr`); disk full, folder missing and files listed before the start; the PC kept awake. Video is always made from frames, by an encoder that is free and fits our licence, to be named by this piece.

*Passes if* killing the render at 10 chance moments loses at most 10 seconds and the picture is the same as without; writing never stops tracing; a full disk loses nothing; an animation of 100 frames has 100 right files.

### 24. Render window, passes, compare

*A person can* see a render come, keep earlier ones in slots, compare two, and get the passes a compositor needs.

*Passes if* the passes add up to the picture; ids are exact at edges; a holdout and a shadow catcher match references; a slot says how it was made.

### 25. Materials in and out of files

*A person can* bring in a glTF or USD material with coat, glass and sheen, send one out, and be told what was lost.

*Passes if* the Khronos sample materials match their reference pictures; an unknown material stays in the file as it came.

## What this stage settles of DECISIONS.md

Open there today, and not to be settled by accident: *Is a shape drawn straight from its recipe?* (3, after test 2); *The view's work for the card* (1 and 4); *What people make on the card* (5, after test 7); *How "the same" is judged for pictures against the old app's* (2); *A picture of a million copies* (10); *A window beside the main one has a card of its own* (1 says whether two windows share one engine).

## What could prove this wrong

| If | Then |
| --- | --- |
| Stages are no quicker than one program (test 3) | One program, reordered where the card can; queues stay for walks and missing swatches |
| Recipes in ray hardware stay too slow (test 2) | Triangles that keep edges for shapes at rest, raced against curved pieces; the recipe stays for edits and for what the camera sees until the owner can't tell |
| Paths through the first hit are slower than stage 2's drawing | The camera's hit comes from drawing the boxes; everything after it stays |
| Short pieces can't keep the window smooth (test 5) | The render rests while a hand moves, and says so |
| Swatches flicker or don't fit at 4K (test 4) | Swatches for bounces only, or only for costly materials |
| Materials as data cost over 2 times (test 7) | Made programs in the background for busy materials, same numbers |
| Loading by hits can't keep up | A bigger base that is always loaded; finals in parts |
| Open Image Denoise can't ship or is too slow at 4K | Our own reuse of frames first, our own network sooner |
| Leaves don't hold 60 with the engine's own shadows | Coarser shadows for leaves in the moving view only, marked; the picture at rest is unchanged |
| The software driver is too slow for the picture checks | Smaller pictures, fewer paths; never a skipped check |

## Looked at (December 30 and 31, 2026)

The sources, with what was read at the source and what only in a summary, are in the findings files. What shaped this file most:

- NVIDIA's RTXDI, NRD, SHaRC, RTXPT, DLSS and neural textures can't go into a GPL program (their licence, clause 4e; not a lawyer's reading). We write our own from the papers.
- Open Image Denoise 2.5 is free and works on one picture at a time. Its version 3 alpha has memory over time but ran only on Intel's cards when read.
- Lipschitz pruning (2025) and Fidget (free) for recipes on the card; hit-based loading as in NVIDIA's free Vulkan samples; Cycles' source for settings, the light tree, adaptive sampling and what it lacks (ranks for glass, glowing smoke in the tree, layers that are cleaned).
- Our own tests on the 4090: the copy back in shape preparation; the lamp proof and the never-stored town; leaves at 4K. All in throwaway programs, none in the app.
- Not checked by a second reader: speeds from papers and makers, often on other cards and at 1080p. Each is measured here before anything is built on it.
