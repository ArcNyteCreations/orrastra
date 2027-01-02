# Stage 5, things that move: design and split

What stage 5 builds, how, in which pieces, and how we know each is done. [DESIGN.md](DESIGN.md) says how things are now. A piece that is finished moves its part of this file there, shortened to what is true, and takes it out here. When the stage is over this file goes.

**Nothing of this is built before stage 4 is done.** Only piece 0, the tests, does not wait. The split is made so that six pieces can begin on the day stage 4 ends (*Order*).

The stage passes when (the plan, section 7), the owner trying it in the program:

1. the painted window of stage 4 shatters and its paint flakes, nobody sees a switch, and paint changed afterward shows on the broken pieces
2. a small fire is approved as a rough run, and its final follows it and looks real
3. a person is posed by grabbing the body, says a line with a feeling on the face and closed lips on every p, b and m, and catches a light and a heavy ball in two ways without a key
4. the hard scenes (*Simple and hard*) hold, each set up by hand in under a minute
5. each of the old app's 613 entries for this stage works, or its piece says why not

**Where it comes from.** Six files of research in the project's shared files, `orrastra/`: `simulations/PICKS-solids.md` and `PICKS-fluids.md`, `people/PICKS-people.md`, `clothes-hair/PICKS-clothes-hair.md`, `world/PICKS-world.md`, `sound/PICKS-sound.md`. They hold the reasons, sources, runners-up, licences and patents. **Each piece begins by reading its own.** Where they and this file differ, this file wins. Earlier tests: `simulations/tests/RESULTS.md`, `simulations/old-solver-test/RESULTS.md`, `people/bend-test/ANSWER.md`. Almost every speed below comes from somebody else's paper or PC; none is a promise.

**What the owner has settled,** and this file only carries out:

- Simple things are easy, and what is underneath is as robust as Houdini.
- No boxes to set up, no contact to switch on. Technical settings are hidden and one click away. One *does it break* switch. Sound of simulations comes by itself.
- Simulations are directed by hand, with marks on the scene, and never by typing. The final follows the rough run that was approved. "What ever looks more real" wins over an exact likeness.
- The body is the rig: no control shapes. What a person posed by hand is law. Breathing, blinking and gaze are on from the start and can be switched off.
- Clothes and hair are made here, both by describing and by drawing. There is one kind of each.
- A town that was generated and tweaked is saved with the scene and never made again unasked. The first style of building is classic fantasy made to look real.
- **The order of things:** people with flesh and faces first; then creatures, feathers, armor and straps; weather early, with land and plants; vehicles and a simple creator of background people later; story editor and film sound last.
- Our shapes stay fields. A new lasting mesh is asked first (*For the owner*).
- All of it works with AI switched off.

**A rule that holds in every piece:** a person under 18 always has a clothing layer. It is part of the body from the import on, at every distance and in every crowd, also after tearing, burning and wetting. There is no setting, script call or render option without it. Shaking flesh isn't offered for that body either.

**Words, as this file uses them.** A *piece* is one pull request of this stage; what breaks off is a *shard*. A *family* is one kind of solver. A *run* is the frames of one world, as in [WORDS.md](WORDS.md); a *rough run* is the quick one, a *final* the fine one that follows it. A *mark* is what a person puts into the scene to direct; in the code it is a *cue*, as `Mark` is taken twice. A *trace* is what something left behind on a thing: a print, soot, a wet spot. *Sheet* is taken by `field`, so moving cloth is *fabric* in the code.

## The choices

### One world, four families

- **Everything that is simulated is in one world with one clock,** as stage 2 built it (DESIGN.md, *Simulations*). All pairs touch from the start. Four families of solvers share it, and a thing belongs to one of them at a time:

| Family | What | How | Crate |
| --- | --- | --- | --- |
| Hard | loose hard pieces, rubble, joints | The old app's rigid solver, ported. Contact against true shapes, a few points kept from step to step | `hard` |
| Soft | cloth, leather, straps, flesh, metal sheets, cords, **and every hard piece that touches one of them** | One Newton solver that goes on until done, never makes a step that makes things worse, and looks at the whole path of each point. Contact without a barrier (Zheng and others, SIGGRAPH 2026), ours in Slang | `soft` |
| Flow | fire, smoke, steam, dust in air; water | One set of sparse tiles and one pressure solver for both. Water is particles on a grid | `flow` |
| Grains | sand, soil, snow, mud, gravel fill | Material points, stiff, with large steps | `grains` |

- **Hair has a small solver of its own,** for guides only. It is pushed by bodies and cloth and doesn't push back. What carries load (a long braid, a cord, a splinter of wood) is a thread in the soft family.
- **The thing that pushes and the thing that is pushed are solved together.** That is the rule that the tests paid for: one step late throws light boxes out of the water. One way serves all pairs: **who is pushed says how much it gives** at a place (`Give`). A hard piece answers exactly, so water and a boat are one solve. Cloth can only answer roughly, because it gives far around the place too; so the two repeat with the true answer until they agree, steered, with a limit that is reported.
- **A hard piece changes sides.** It is in the hard family while it touches only hard things and in the soft one while it touches something soft, as a body of 12 numbers. It changes at the end of a pass and keeps its speed and the push of its contacts. What lies on it goes along, up to 2,000 pieces. Beyond that the two families trade pushes by the rule above.
- **Nothing learned is in a simulation or a final.** Nothing is trained on a body that somebody brought in.

### One clock

- **The same bytes twice holds for one card and one driver.** Every run writes down both. If a run goes on after either has changed, it starts from its last kept state as usual, and the run says from which frame on it was another card or driver. Everything before stays as it is. An approved run isn't made again for it.
- **Time in a run is counted in whole ticks,** 705,600,000 a second. All usual rates of pictures and of sound fall on whole ticks, so nothing drifts over a long film. The scene's frames a second become an exact fraction (24000/1001). A rate typed as 23.976, 29.97 or 59.94 is read as the film rate it stands for, and the field shows the fraction; any other number becomes the nearest whole number of ticks a frame. Keys stay where they are, at frames.
- **A frame is cut into passes, a pass into steps.** In a pass each family takes as many steps of its own as it needs; at its end they meet. How many follows from the things themselves (speed, size of a cell), for each island of things that touch, and is written into the run. It never follows from the PC, from free memory or from something far away.
- **Animated things are asked at the moments of the steps,** not at frames, so a fast hand moves evenly and nothing is jumped over. A pose is therefore worked out at any time and never read from a neighbor frame.
- **What can be worked out from place and time is not stepped at all:** wind in plants, rain, far water, clouds, snow and wetness of weather, the day of a person in a town, breathing, blinking, flicker. So any frame can be jumped to, and a world of any size costs what is in sight.
- **A town and the weather have a clock of their own,** the date and hour, which the shot's clock is laid on. Slowing a shot doesn't slow the sun unless asked.

### What a run writes down

Stage 2 keeps a frame (what is seen) and a state (what is needed to go on). Four things are added, and they go in with piece 1, because nothing can work them out later from finished frames:

- **Events:** a touch, a break, a split, a birth, a light, a going out; the exact tick, place, both things, both materials, push and energy. An event's id comes from the two things and the order of their touching, never from a row number, so what hangs on it by hand survives a new run.
- **Levels:** slow curves for each object or patch, at the steps: how hard it slides, burns, flows, and the force under a foot. 24 a second are not enough to hear a thing by.
- **Pushes:** what each thing got from the other families. The final needs them (below). Each is written by its **place on the thing** (on the pattern, in the recipe, at rest in the body), never by point or row, because the final's cloth is finer and lies a little elsewhere.
- **Which marks were met,** and by how much the others were missed.

Sound, sparks, dust, traces and the view of a mark all read this one record. **Nothing is simulated twice for its sound.** Tiny events are merged in the solver, with their count and energy kept.

### Rough, approved, final

The rough run plays within a second of the change. When it is right, it is approved, and a final follows it. What that means for each kind is one table for the whole app:

| | In the final | Shown by tests? |
| --- | --- | --- |
| Events: what breaks, when, which cracks; when a fire goes out | The rough run's, exactly. A final never invents one | rule |
| Loose hard pieces, big shards | The rough run's motion, played back. What hangs on cloth (a buckle, a rivet) goes with the finer cloth instead | rule |
| Fire, smoke, dust | Air, warmth and smoke held **loosely**: only shapes over about 3 rough cells, over a tenth of a second. Never the fuel | **yes,** small and big, and the owner loved it |
| Water | Slow large motion and the level held the same way. Splashes, sheets and drops are free | no: test 6 |
| Cloth, flesh | Large slow shape held the same way where nothing touches; near a touch free | no: test 12 |
| Sand, snow | Held while it flows. Let go as it comes to rest, or the heap creeps | no: test 7 |
| Small bits, spray, foam, mist, drawn grains | New in the final; may be made anew without running anything else | |

- **So a final runs one family after the other,** hard, soft, grains, water, gas. Each takes the others as they already are, and gets their pushes from the rough run. That is why the rough run writes its pushes down. No family waits for another, each can be stopped and resumed, and only what changed is made again. Cloth and flesh stay together, as they are one family.
- **One dial:** *follow closely* to *follow loosely*, at loosely from the start.
- **A take is made by itself** each time something is run. It is a list of frames, with the marks, settings and seeds that made it. Any take can be kept, branched from a frame, compared, and mixed by object. Undo covers the directing and never deletes frames.
- **Before a final** the app says how long, how much on the drive, and what it can't show ("drops under 3 cm").
- **Amounts are liters, kilowatts, kilos and cubic meters,** never so much for a cell. Otherwise a finer final pours more.

### Marks: one record for all directing

Six files each asked for something a person puts down in the scene to say what should happen. They are **one record** (`Cue`): an id; what it asks; of whom, by lasting name; where, hung on a place of a thing; when, a span of ticks; how strongly; and how strictly (*exactly*, *within so much*, *a hint*).

- It serves: break here, along this line, this side survives; land here, stop here, pass through here; an arrow for a push; a blast; light it, put it out; catch this, hold it here; this foot stands; look there; wet this; a gust; lightning; a sound here.
- It is moved, copied, keyed, hidden and undone like an object, and has a strip on the timeline.
- **After a run each says: met, missed by so much, or not used.** A mark that physics can't meet is shown as missed first; *Force It* is a button, and the take is labeled.
- A mark is what is wanted. **What happened is never a mark:** that is an event or a trace.
- A mark that was worked out (a foot found standing in a recording, a grip suggested) is the same record with *found* on it, and becomes the person's own once it is touched.

### Traces: what is left behind

- **A print, a track, soot, a wet spot, a scratch or melted snow** is a trace: what, where on which thing, when, how much. It goes into the thing's layers (stage 4, piece 22) or, on loose ground, into the shape of that spot. At rest it costs nothing.
- **There is one amount of water on a surface,** in liters a square meter, and three ways to get it, in this order: the weather's table, worked out from place and time; what a run left there; what a hand painted. A run begins with what the table says for that moment and from then on rules the places it touched. Snow goes the same way. The same number darkens the material, weighs on cloth, and changes the sound.
- Water changes its form without losing any: a mark in the surface, a film that runs and drips, full water. Each handover moves liters.

### Broken things

- **A broken thing stays one object:** the untouched recipe, a list of what happened to it, and the motion of its shards. A shard is a region of the recipe, cut by a list of crack faces *beside* the recipe, so 400 shards never make a recipe of 400 steps. Bevels, paint and layers stay exact, and the crack's inside shows what the thing is made of.
- **Cracks are laid by the material's rule at the real hit,** not simulated. Stress says whether it breaks and how far they run. Lines a person drew win over the rule. Plain, toughened and laminated glass are three rules with measured numbers; stone and plaster are cells bent by noise; wood is long cells along the grain, with bundles of fibers near the break.
- **Metal isn't broken but bent:** a skin of the part is solved as a shell that keeps its bend and stretch. The result is saved as a **bend of the recipe**, so paint and bevels move along, and no mesh stays.
- **Each thing that happened is a line in a list** and can be taken out, moved or redone: one claw stroke, one hit.

### Bodies

- **The order in which a body gets its shape,** the same everywhere: keys and marks give the wanted pose; the whole-body solver keeps pins, limits and balance; life is added, where hands and feet are free; the live skin bulges by muscle and by stored fixes; in a final, flesh is solved and takes the live skin's place. Each layer can be switched off alone.
- **One solver of small steps** (damped least squares over the joints) poses people and creatures, plants feet, closes hands, fits recorded motion, and, with a face's shapes instead of joints, pulls faces and closes lips. It is built first and alone (`pose`). No learned model.
- **How it is drawn while it bends: from its field alone, by walking** (`walk`, found January 1, 2027). The field is worked out once, at rest, and never again. A thin layer of small cells around the skin is bent each picture. Only the outer side of that layer goes to the ray hardware, as a fence nobody sees: it says where to begin looking. From there a ray goes from cell to cell through the sides they share, on one unbroken line through the body at rest, so what is seen, its roundness, its pores and its cuts, comes from the field. One look at the far end of a cell proves it empty; shadow rays start in the cell where the eye's ray ended; rays of the eye, the sun and the sky get a pass each. On the owner's card at 4K, three rays a pixel, one plain material: 5.2 to 5.4 ms with one arm filling the view, 2.8 to 2.9 with 12 arms; **with pores as real shape 8.5 to 8.8 and 4.5 to 4.6** (skin triangles 0.9, the cells of our first test 24 to 42). Only made-up shapes were tried, so **test 19 comes before building.** This is a default, which the owner can change. Skin triangles that carry the field's facing and color are the fallback if the test fails; they would be a mesh that lasts, so the owner is asked first.
- **Flesh is never simulated while posing.** What is live is labeled as live. It settles when the hand rests, and a final solves it with the clothes, in one solve, so a strap presses into flesh.
- **An animated body wins against everything, but gives a little where there is no room.** Skin pushes with a strong, finite force. Where an arm pinches cloth, the overlap is small, calm and listed by frame.

### What is worn and grown

- **A garment is a program with plain settings and a stack of layers,** not a mesh: panels, seams, folds, hardware. Describing fills the settings, drawing changes the pattern, pulling a hem on the body changes the setting behind it. What no setting covers is a kept offset.
- **Dressing goes from the inside out,** at the height, place and speed of the shot's first frame. Each settled layer carries the next, then all move together.
- **Before a run the app looks for where it can't fit,** over every pose of the shot, and **names the spot**, not only the girth: our test showed that trousers with four times the room stretch just as much, in two spots at the seat seam and the waistband.
- **Hard things on soft ones are exact solids:** plates from an offset of the body, buckles, rivets, rings. The way a strap goes through a buckle is stored and never searched for.
- **Hair, fur, feathers, scales and quills have one groom:** roots on lasting places of the skin, a few guides, clumps that can be picked up, and a stack of layers in which a cut of the hair is a step like any other.
- **Moving cloth, leather and the vanes of feathers are drawn by `walk` too:** one layer of cells holds the whole thickness, both its outsides are the fence, and at rest the cloth is a formula (a flat piece, a round rim, threads), so no field is stored. Measured as above: folded 2.6 to 2.8 ms, crumpled 5.1 to 5.4, with woven threads as real shape up to 6.2 (a sheet of triangles without thickness 1.0). Also a default that the owner can change.
- **Said plainly:** how cloth *moves* is still worked out on a net of points, as flesh is, and the cells hang on that net. Nobody sees or edits it.
- **Points must sit closer together than a crease is round:** half a millimeter at sharp ones. The solver's points are much farther apart, so finer ones are put between them on the card, smoothly, and the finest only where it creases.
- **Everything goes through one narrow door** (`Fabric`): a place on the pattern and a moment in; a place in the world, a facing and a thickness out. Nothing outside `soft` and the drawing of it may know what is behind that door. So if test 19 fails for cloth, a thin sheet of triangles can take its place, after asking the owner, and no other piece changes.
- **A shape added onto a field** (threads, pores) is scaled down until it never promises a ray more free way than there is. Else dark dots appear.

### The world

- **Decide coarse, once, for the whole area, and save that.** Heights, rivers, large trees, streets, plots and houses are scene data. **Make all that is fine from it, one tile at a time,** from the saved part, the place and a lasting name, so a tile made alone is the same as in the whole. Each rule says how far around it looks; one that needs everything may not run while flying.
- **A change by hand is a record on a lasting name.** It survives a new rule, a new seed and a new density. When its thing is gone it waits and is listed.
- **Land is a kind of shape of its own:** tiles of heights, met by rays through a tree of highest and lowest. No mesh. Cliffs, caves and arches are our solids joined to it.
- **Forests need no third level of the ray hardware.** What a page holds depends on distance: near, limbs and clumps that move; then whole plants; then patches of plants baked into one; then averages. A plant has some hundred pieces near by at most, whatever its kind.
- **There is one wind** (`weather`), a function of place and time, with gusts as objects, sheltered by land and houses. Where a simulated gas is, its speed is added. Cloth, hair, plants, smoke, rain, waves and sand ask this one and no other.
- **Ground gets simulated only where something touches it.** The tile under a foot runs as grains; when it rests, it becomes a trace.
- **Crowds share moving bodies:** about 300 mixes of body, clothes and moment of a walk are bent once a frame, and thousands of people are placed copies of them, each with its own colors, size, speed and moment.

### Sound and film

- **Physics gives the ring, the moment, the loudness and the distance; real recordings give what the ear knows too well:** cloth, steps, crumpling, crackle, wide water. Which recording, how loud and how bright follows the run's levels.
- **The sound on the timeline comes early** (piece 8), because lip sync and animation need it. All else of sound, and the story editor, comes last, as the owner ordered.
- **A film is a document of its own** that names scenes. It has one main row of shots that closes its own gaps; titles, sounds and texts hang on a shot; takes lie inside a shot.

### Simple on top, everything below

- **The first try needs no setting.** Drop it, light it, pour it, hit it. What a thing is made of says the rest. No word on screen names a solver, a step or a cell until *Technical* is opened.
- **Underneath are nodes.** Each of these acts makes nodes that can be opened, wired and changed, with formulas in every step, and own forces and rules. So a simple campfire and a tuned one are the same thing, one opened further.
- **Refusals and limits are said in words:** what was not met, which thing blew up, what the cells can't show. A blow-up stops the run, keeps the good frames and names the thing.

### Where the research files disagreed, and what holds

| Question | One said | Another said | Here |
| --- | --- | --- | --- |
| Cloth in water | To and fro, steered; one solve only if that fails | One pressure solve that asks the cloth | The same loop seen from two sides. Water's solve asks how much the cloth gives **from the start**, then repeats. Test 8 measures it against plain to and fro |
| How long one step of a solver is | Few big steps for soft things | Steps by the speed of air and water | Each its own, meeting at the end of a pass |
| Why fitted clothes stretch | Cut too tight | Tried: not width, two spots | The second. The check names the spot; the limit for each fabric stays in the solver |
| A hard piece on sand | The published way: a frame late | In the same solve where possible | By `Give`, as with water. The published way, a frame late, throws light things |
| Threads | Rods in the soft solver | Hair in a rod solver | By load: *One world, four families* |
| Bending plants | Springs for near plants | By formula from the wind | By formula. Only what a body or a blast touches gets the soft solver, and is given back at rest |
| A catching arm | Simulated | Keys are law | A small simulation in the joints of `pose`, on a layer of its own that fades out, never in the soft family |
| Wetness | Numbers on cloth | A table from the weather; a film | One amount, three sources (*Traces*) |
| When sound is built | All of it last | Lip sync and keys need it | Only the timeline's sound comes early |
| Crowds | Bodies as placed copies | Pages with parts by distance | The same pages. A moving body is one more thing in them |

### What the scene must say from the start

What no later step can add, so it goes in with the piece that first needs it:

- the frames a second as a fraction; a run's ticks
- of a run: events, levels, pushes, the steps taken, which take, the rough run that a final follows, which solver's version made it, and on which card and driver
- a mark, as above, and for a found one what found it
- a trace: what, on which thing and place, when, how much
- of a broken thing: the list of what happened, each with its hit, its seed and its crack faces; the name of each shard, from its crack and not from a count
- a body: its parts with their kind (leg, arm, wing, tail), limits, skin at rest, all shapes that were in the file, its age; what of it was changed here, apart from what came in
- a pose key: only the parts that were moved; a contact, as a mark
- a line: words, sounds and their moments, apart from the mouth made from them
- a recorded motion as it came, its source and licence; each fix as a layer
- a garment: program, settings, offsets, layers in order, fabric, where each panel's points lie on the pattern; a strap's way through its hardware
- a groom: roots as places on the skin, guides, layers in order, cuts with section, direction and line
- land: solved heights, the strokes before and after the wearing down, water paths, the version of the rule
- a plant's skeleton with a name for each bud; a town's streets, plots, house records, people and their days
- a change by hand of one of many, by lasting name; places as a corner of a tile in 64 bits and an offset
- a sound as an edit of an event, not as a file on a track

A tool that needs something of this kind changes this list first.

## Tests first

Throwaway programs, written down with the PC and the numbers in the shared files, never in this repo. Each begins with its smallest size, goes up only when that holds, and has a hard limit on one send to the card. Limits are set before the run. **Now** means that it needs nothing of stages 3 and 4, so it can run while stage 4 is being built.

**On the owner's RTX 4090,** the most deciding first, one at a time:

| | Test | Decides | Passes if | When |
| --- | --- | --- | --- | --- |
| 1 | **Published contact on our hard scenes:** libuipc with `al-ipc` (Apache-2.0, a ready Python package): a yanked strap, 5.7 kg on canvas, a bar at 20 m/s through cloth, 5 layers, 1,920 hard pieces on cloth; and with it one bent arm of 60,000 tetrahedra under a strap | the whole soft family: 18, 19, 21, 29 | nothing passes through; the strap stretches within 1 point of 2.8 %, the canvas near 1.8 %; no more than twice the old solver's time; time for the arm known. If it fails, ZOZO's contact (Apache-2.0) takes its place | now |
| 2 | **Pressure alone:** a tank with a slanted wall and a floating box, 1, 8 and 64 million cells | finals of water and fire at any size: 31, 32, 37 | each round leaves the same share of the error at every size, within a fifth; 64 million cells under 0.5 s | now |
| 3 | **That contact in our own Slang, in single precision:** strap and bar only | whether our card programs can carry test 1 | the same answers as in test 1 | after 1 |
| 4 | **The arm in our own solver:** 24 steps of 2 rounds, as the old app, against 2 steps until done | if a whole body's flesh takes seconds or minutes a frame: 19 | the same shape within 1 mm, at least 3 times quicker. Before it, one frame of the old app's flesh with the card at full clock | after 3 |
| 19 | **A real body and a real garment by `walk`:** a whole person from a character program with face, fingers and toes, in ten poses from lips shut to a deep squat; then a shirt of several panels that the old solver moved on it, and over it a second layer; fabric 1, 0.3 and 0.1 mm thick; 4K, three rays a pixel, then with a real material and with blur. Stays on the owner's PC, nothing of it comes here | how bodies and fabric are drawn: 9, 10, the fabric in 18, and with it 21, 22, 25, 46 | the clothed person filling the view under 8 ms for the rays with pores in the material, and under 12 with pores as real shape, bending and trees under 2 ms; 300 million rays counted on the card, and the cause known of any that goes through (one in 42 million did in the cloud); how much passes of their own for eye, sun and sky rays still gain with the material in is written down; lip corners and finger roots looked at up close; the card's memory for it under 1 GB, and known for each garment. If only thin or layered cloth fails, bodies go on. If it fails, skin triangles, after asking the owner | now |
| 5 | **A forest in our pages:** 1 km² with 2 million plants of 10 kinds, one a spruce with needles, real materials, the engine's own shadow rays, 4K with a quarter of the pixels while moving. Every plant alone; what a page holds by distance; patches placed many times | 42, and stage 3's piece 12 | the second way at 30 pictures a second or more with one bounce, under 12 GB. Under 15, the camera's leaves are drawn and rays serve light only | when crowds are in the engine |
| 6 | **Water that follows:** a falling wall of water hits a post, a ball drops in, a thin pour; rough cells 4 cm, final 1 cm; free, held by speed, held by speed and level, a shell | the final of 32 | the smoothed surface within 1 rough cell for 95 % of it; the front within 1 frame; liters within 1 %; nine tenths of the free run's spray; nothing syrupy. The free run has to fail the first | after 2 |
| 7 | **Sand:** a column as high as its radius falls; rests 20 s; boxes 10 times and a tenth as dense on it; 4 times finer; the old snow shots | 33 | runs out to 1.24 of its radius within 15 %; creeps under 1 mm; no jump; the finer one within 1 rough cell. If the first three fail, the old app's small steps stay | now |
| 8 | **Cloth in water:** canvas laid on water, a curtain dragged through, lifted out dripping; asking the cloth from the start against plain to and fro | the rule of `Give` for soft things: 34 | at most 10 rounds a step; liters within 1 %; nothing through a raincoat; no jump of light cloth | after 2 and 3 |
| 9 | **The painted window:** one pane, plain glass, one ball | 27, 28, the stage's first point | the owner sees no switch; repainting shows on every shard | when stage 4's piece 22 is in |
| 10 | **A crowd:** 300 bending bodies, 5,000 placed, 4K | 46, and the pages for 10 | ready in under 4 ms a picture; the owner finds no twins in 10 s | when bodies bend in the engine |
| 11 | **Land:** 8 x 8 km at 1 m by rays through heights, against triangles, seen from 2 m and 2 km up | 39 | at most 1.5 times the time of triangles. Else the owner is asked about triangles | when 3's recipes are done |
| 12 | **Cloth that follows:** a cloak in wind and a sleeve on a bending arm, rough at 2 cm, final at 0.5 cm, held loosely with the pushes played back | the final of 18 and 21. Nobody has shown this; it is our own guess | outline within 2 rough lengths for 95 % of the frames; folds finer than in the rough; no jerk where the hold lets go at a touch | after 3 |
| 13 | **Putting out the 2 m fire** with a hose, then a closed room that opens; cold smoke held the same way | 31, 35 | it goes out in the final within a quarter of a second of the rough run; with the oxygen part off it does not | after 2 |
| 14 | **A blast:** 30 bricks, a curtain, a pool; in the open and in a room with a door | 35 | rough and final push the same within 5 %; the room blows out through the door | after 13 |
| 15 | **The sea's edge:** a boat leaves a patch of full water | 37 | under 5 % of the wake comes back; it goes on outside | after 2 |
| 16 | **A wing of 80 feathers** opens, closes, opens, all pushed apart at once | 25 | no crossing over 0.5 mm, no jump over 2 mm a frame, the same when scrubbed | after 3 |
| 17 | **Motion from video:** two free models on five clips made for it | an option of 12 | feet slide under 20 mm after our clean-up; installs without work by hand. Else video waits | now |
| 18 | **A 20 m waterfall** with water, spray and air in one solve, against our way | an option of 37 | clearly better to the owner's eye, at most 3 times slower | last |

**Without the owner's PC,** on a processor or the software driver, all of them **now**:

| | Test | Decides | Passes if |
| --- | --- | --- | --- |
| a | True distance near cuts, seams and thin wires, from the recipe | 2: grips, feet, cloth and hard contact all lean on it | within a tenth of a millimeter in the band near the surface, and never on the wrong side |
| b | Ten everyday poses from one rest pose, at most six pulls each; then a touch without a move | 11 | 99 of 100 moves under 8 ms for 150 joints; the touch changes no number. The owner says which look like a body: seven of ten |
| c | Lips closed last, on a free head, under every expression | 15 | the gap is zero on every p, b and m, and nothing else of the face moves visibly |
| d | Trousers with a drawn curve at the seat, a waistband of its own, finer triangles there, each alone | 20, 21 | 99 % of the edges under 2 % at rest and under 5 % in a kick |
| e | Grips on 30 things made for it, after a | 14 | none crosses the thing; each holds its weight |
| f | The same ball in felt and in steel, caught | 14 | the arm doesn't shake; the owner can tell which is heavy |
| g | Steps on stairs, a slope, a turn; then walk, trot, gallop and a six-legged run from charts alone | 13, 17 | feet slide under 3 mm; the owner judges the animals |
| h | Recorded motion on a tall, a short and a heavy body | 12 | 1,000 frames in a second; no standing foot in the floor |
| i | Moments of sounds in 60 spoken lines, English and Japanese, against lines timed by hand | 15 | half within 20 ms, no p, b or m missed |
| j | Finer wearing of land by tiles with borders of 32, 128 and 512 cells | 39 | heights within 5 cm at 128. Then it takes the place of the formula |
| k | How a plate and a bell ring, worked out by `faer` | 49 | pitch within 1 % of the formula, and the time known |
| l | Echo of an empty box room | 51 | echo time within 10 % in every band, the same bytes twice |

**What follows from a test is written in here** before the piece begins. The numbers of tests are names, not ranks: 19 came last and stands where it belongs. Tests 1 to 3, 19, a and b have to be answered before building starts, because they shape the joints of the base; test 4 before piece 19, and each other one before the piece it names.

**By eye and by ear,** in blind pairs, with the piece and not before: our hits against recordings; steps and cloth from recordings against rules alone; a poured glass; steered against looped fire; far forest against the full one; gullies by formula; snow by table; a haircut by sections against one by brush.

## Simple and hard

Each hard scene stands beside a simple one. **The simple one takes no setting at all. The hard one is set up by hand in under a minute and then holds.** They are made by code, with neutral things, and each piece is tried on its rows. Every one of them is also stopped halfway and resumed to the same bytes, and has a final with the same events as its rough run.

| | Simple | Hard | Pieces |
| --- | --- | --- | --- |
| H1 | A glass falls and breaks | The painted window, plain, toughened and laminated; repainted afterward | 27, 28 |
| H2 | A can is dented by a thumb | A car door ripped off, claw marks through the frame, trim and wires last | 29 |
| H3 | A twig snaps | A beam breaks slowly over an edge, hangs on its last fibers, is twisted off | 30 |
| H4 | Blocks are stacked | Stack of 30, 100 times heavier on light, a coat on a hook, a strap on a shoulder: nothing moves 1 mm in 60 s | 26, 18 |
| H5 | A cloth falls on a table | An anvil on silk held at four corners, then one is cut; a truckload of rubble on a tarp, then the tarp is pulled | 18, 26 |
| H6 | A shirt is put on | Seven layers of cloth, leather and plates on a person who punches, kicks and falls: no layer swaps, under 5 % stretch | 21, 22 |
| H7 | A belt is buckled | A leather pack with 15 kg of loose hard things on a runner; straps press into coat and flesh | 22, 19 |
| H8 | A flag in the wind | A blade at 30 m/s through a hanging cloak, and its flat side | 18 |
| H9 | | Started wrong: a shirt half inside a chest, two sheets knotted through each other | 21 |
| H10 | Two people shake hands | Two people wrestle, clothed, with flesh on | 19, 14 |
| H11 | A glass is filled | Filled to the brim, knocked over; it runs off the table and soaks a cloth | 32, 34 |
| H12 | A campfire | Two fires of other colors and a flood meet in a closed hall; one goes out, one doesn't | 31, 35 |
| H13 | A pond with a duck | A ship in a storm, 60 s, the camera crosses the surface; a dam breaks over loose houses | 37, 32 |
| H14 | A handful of sand | An avalanche takes a fence along; a hand comes out of the snow | 33 |
| H15 | A candle is blown out | A house blown up in snow: fireball, dust, thrown snow, a melted ring | 35 |
| H16 | Someone waves | A cloaked person walks out of a lake; sand sticks, dries and drops off | 34, 33 |
| H17 | A dog walks | A winged, feathered, armored creature with six limbs turns on a slope and folds its wings | 17, 25 |
| H18 | One tree in a breeze | From a bootprint in wet ground to the whole forested valley, in gusts and rain, in one flight | 42, 43, 39 |
| H19 | A house on a field | A village on a slope at dusk, 1,000 people, lamps, snow; one window changed by hand, the rule run again | 44, 45, 46 |
| H20 | | Ten calm minutes: a pool, a heap of sand, a candle. Nothing creeps, flickers or loses a drop, and it costs almost nothing | all of flow and grains |

## Who judges

Numbers say that it holds. Whether it looks alive only the owner can say. Work doesn't stop for that: samples and small builds are sent as a group is done, the piece passes on its numbers, and what gets a *no* is changed before something is built on it. Builds worth trying by hand: when a body can be posed; when the window breaks; when a person says a line; when a fire's final follows; when a village stands in the rain.

## Checklists

**Small things are part of done,** as in stages 2 to 4. Every piece names its lines, and its pull request goes through them one by one: *works*, *not needed because*, or *comes with piece X*. A reviewer tries five at random. The lists are in the shared files: `tool-details/` (O to X), `simulations/research/` (SE, SC, SB, SF, SD), `world/01` to `06` (W from 200), `people/08-tool-details.md` (P1 to P07), `sound/SMALL-DETAILS-sound.md` (SN). A range means its lines that are marked stage 5. As the lists stood on January 1, 2027, all 1071 lines are here once, and so are the old app's 613 entries in `tests/old-app/coming.tsv`; `orrastra/stage5-lines.py` checks both and prints this table.

| List | Piece, and its lines |
| --- | --- |
| O: 01 Objects (3) | **1:** 46; **6:** 123, 129 |
| S: 02 Selecting (3) | **1:** 37; **4:** 61; **6:** 79 |
| F: 03 Files (2) | **12:** 129; **4:** 130 |
| V: 04 View (1) | **6:** 76 |
| C: 05 Cutting (2) | **10:** 10; **6:** 184 |
| P: 07 Paint (3) | **10:** 109; **34:** 149; **28:** 150 |
| R: 08 Camera (8) | **6:** 75 to 101; **52:** 102 |
| A: 09 Animation (169) | **6:** 01 to 49, 89, 90, 92, 93, 97 to 99, 129, 137 to 142, 145, 146, 149, 152, 154, 162, 164 to 166; **7:** 50 to 70, 135, 136, 150, 151, 153, 168, 169; **11:** 71 to 88, 100, 163, 167; **14:** 91, 94, 95; **16:** 96, 108, 109, 117 to 121; **12:** 101, 122 to 127; **15:** 102 to 107, 110, 111, 147, 148; **8:** 112 to 116, 161; **9:** 128, 130 to 132; **17:** 133, 134, 155 to 160; **1:** 143, 144 |
| T: 10 Cloth, hair, simulation (230) | **20:** 01 to 30, 43 to 45, 54, 56, 58, 59, 186 to 189; **21:** 31 to 42, 47 to 53, 55, 57, 190 to 192; **22:** 46, 218 to 222, 224 to 231; **23:** 60 to 79, 84, 85, 158, 180, 197 to 204, 206, 207; **24:** 80 to 83; **25:** 86 to 89, 208 to 217; **4:** 90 to 94, 96, 100, 102 to 106, 108, 147, 148, 150 to 154, 156, 174, 177; **1:** 95, 97 to 99, 101, 107, 109 to 113, 115, 117 to 119, 121 to 123, 131, 149, 155, 157, 176; **26:** 114, 116, 120, 125 to 130, 164, 165; **27:** 124; **31:** 132 to 134, 137 to 139, 171, 172; **32:** 135, 136, 169; **38:** 140 to 144, 159 to 163; **3:** 145, 146; **18:** 166 to 168, 178, 179; **37:** 170; **34:** 173; **29:** 223; **46:** 193, 205; *out* 181 to 185, 194 to 196 |
| W: 11 World, and the new ones from 200 (283) | **39:** 01 to 18, 200 to 214; **40:** 19 to 24, 410 to 413; **41:** 25 to 30, 250 to 281, 286, 287; **5:** 31 to 41, 62, 135, 320 to 338; **42:** 42 to 52, 54 to 61, 63, 282 to 285, 288; **43:** 53, 75 to 80, 82 to 87, 400 to 405, 416 to 419, 422 to 429; **33:** 81; **50:** 88; **44:** 65 to 71, 470 to 473, 480 to 482; **45:** 474 to 479, 483 to 501; **27:** 89 to 99, 101 to 104, 109 to 111; **26:** 100, 105 to 108; **29:** 112; **4:** 113, 114, 116; **1:** 115; **38:** 117 to 123; **46:** 124 to 126, 540 to 569; **37:** 406 to 409, 414; **36:** 415; **34:** 420, 421 |
| X: 12 Sound (33) | **1:** 31; **7:** 52; **8:** 82 to 95; **49:** 96 to 99; **51:** 100; **53:** 101 to 106; **52:** 107 to 112 |
| SE: Simulation, engine (6) | **4:** 11, 14; **2:** 15 to 17; **26:** 18 |
| SC: Cloth, flesh, hair (42) | **21:** 01, 02, 05, 11, 12; **4:** 03, 37 to 39; **1:** 04; **18:** 06 to 10, 14, 16, 17; **34:** 13; **3:** 15; **22:** 18; **19:** 19 to 25; **9:** 26; **24:** 27 to 30, 33, 34; **23:** 31, 32; **36:** 35; **25:** 36; **29:** 40, 41; **46:** 42 |
| SB: Breaking, grains (40) | **27:** 01 to 08, 10 to 12, 14 to 17, 23 to 25, 39; **28:** 09; **30:** 13; **29:** 18 to 22; **26:** 26 to 30; **33:** 31 to 34, 36, 37; **34:** 35; **4:** 38; **49:** 40 |
| SF: Fluids, fire (33) | **4:** 01 to 06, 30 to 32; **31:** 07 to 10, 13, 15 to 19, 33; **35:** 11, 12, 14; **32:** 20 to 23, 27 to 29; **37:** 24, 25; **34:** 26 |
| SD: Directing (44) | **3:** 01 to 23; **4:** 24 to 44 |
| P1: People, posing (13) | **11:** 01 to 13 |
| P2: Faces (20) | **15:** 01 to 15, 18 to 20; **9:** 16, 17 |
| P3: Bending (10) | **10:** 01 to 10 |
| P4: Flesh (22) | **19:** 01 to 22 |
| P5: Motion (13) | **12:** 01 to 13 |
| P06: Hands (14) | **14:** 01 to 11, 14; **13:** 12, 13 |
| P07: Creatures, life (29) | **17:** 01 to 06, 08; **25:** 07, 14 to 16; **19:** 09; **22:** 10 to 13; **16:** 17 to 28; **9:** 29 |
| SN: Sound, story (48) | **49:** 01 to 13; **50:** 14 to 18; **51:** 19 to 24; **53:** 25 to 29; **8:** 30 to 35; **52:** 36 to 48 |
| The old app's entries (613) | Sewing pattern editor (49) to 20; Water, fire, smoke, sand (45) to 1, 4, 24, 26, 31, 32, 33, 38, 43; Plants and scatter (41) to 41, 42; Terrain (36) to 39; Hair (34) to 23; Machine rigs (33) to 17; Creatures, feathers, armor, stone hide, straps and buckles (31) to 17, 22, 25; Room echo, AI effects, creature voices, sound assembly (29) to 51, 53; Keys and timeline (26) to 6, 7; Particles, flocks and forces (22) to 38; Expert rig tools (21) to 17; Story editor (21) to 52; Breaking, metal (20) to 27, 29; Skin tools (20) to 48; Villages (19) to 44, 45; The two people creators (15) to 46; Whole-body posing (15) to 11; Ready effects (14) to 38; Melting, acid, rust and ice on parts (14) to 36; Arranging the scene (13) to 5, 17, 18, 26; Flesh (11) to 19; Cloth and sewn outfits (10) to 21, 18; Ready motions, walking, motion capture (10) to 12, 13; Faces and speech (10) to 15; Import and export (10) to 4, 8, 9, 12, 17, 23, 43; Vehicles (9) to 47; Sound from simulations (8) to 49; Weather (5) to 43; Timeline sound and voices (4) to 8, 53; Glowing screens in the scene (4) to 38; Breathing, blinking, gaze (4) to 16; Saving simulations (2) to 4; Ready outfits (2) to 20; AI texture painting (2) to 53; AI control (2) to 1; CC4 import (1) to 9; Math, value and text nodes (1) to 17 |

*Out:* T-181 to T-185 and T-194 to T-196 are about turning bought clothes and hair into ours. The owner makes all of it here.

## The pieces

One pull request each, or a few where a piece says *in parts*. **One writer for each part of the code.** New crates, each with a real edge: `contact` (true distances near a surface, who is near whom; knows no solver), `physics` (clock, events, pushes, `Give`; knows no family), `soft`, `hard`, `flow`, `grains`, `breaking`, `pose` (the whole-body solver; knows no window and no bodies' files), `body`, `garment`, `groom`, `land`, `plants`, `weather`, `town`, `sound`, `film`. A piece that finds it doesn't need one leaves it out. None knows the window; cards run in the simulation's own process (`core/worker.rs`), not in the window's.

| | Piece | Own part | Needs here | Of others |
| --- | --- | --- | --- | --- |
| 0 | Tests | shared files, not this repo |  |  |
| 1 | The world of a run | new `physics`; `nodes/world.rs`, `core/worker.rs`, `nodes/runs.rs` | 0 |  |
| 2 | Touch | new `contact`; distances in `field` | 0: a | S3 3 |
| 3 | Marks | `scene/cues.rs`, `tools/cue`, their strip on the timeline | 1 | S4 1, 2 |
| 4 | Rough, final, takes | `core/simulations.rs`, `window/panels/takes.rs` | 1, 3 | S3 23 |
| 5 | Names for millions | `geometry` ids and places, a new placing node, `core/commands` for copies |  | S3 10; S4 10 |
| 6 | Keys and timeline | `core/commands` for keys, `window/panels/timeline.rs` |  |  |
| 7 | Curves, layers, strips | `window/panels/curves.rs`, `scene/actions.rs` | 6 |  |
| 8 | Sound on the timeline | new `sound`; `window/panels/timeline.rs` for its rows |  |  |
| 9 | Bodies in | new `body`; `exchange` for its part |  | S4 25 |
| 10 | Bodies that bend | `render/bodies`, `view` | 9; 0: 19 | S3 11, 16 |
| 11 | Posing by pulling | new `pose`; `tools/pose` | 9 for real bodies | S4 1 |
| 12 | Motion in | `body/motion`, `exchange` | 9, 11 | S4 25 |
| 13 | Walking and standing | `body/walk` | 11, 2, 12 |  |
| 14 | Hands that hold | `pose/grip`, `body/hands` | 11, 2 |  |
| 15 | Faces and speech | `body/face`, `window/panels/lines.rs` | 9, 11, 8 |  |
| 16 | Alive from the start | `body/life` | 9, 11 |  |
| 17 | Creatures and machines | `body/build`, `tools/rig` | 11 | S4 9 |
| 18 | The soft solver | new `soft`, in parts | 1, 2; its fabric 10, and 0: 19 |  |
| 19 | Flesh | `soft/flesh`, `body/flesh` | 10, 18 |  |
| 20 | Garments and patterns | new `garment`; `window/panels/pattern.rs` |  | S4 12, 24, 35 |
| 21 | Dressing | `garment/dress` | 20, 18, 9 |  |
| 22 | Leather, straps, armor | `garment/hard`, `tools/strap` | 21, 17 | S4 11, 15 |
| 23 | Hair and fur | new `groom`; `tools/groom` |  | S3 15; S4 17 |
| 24 | Hair that moves | `groom/move` | 23, 1, 2 |  |
| 25 | Feathers, scales, quills | `groom/cover` | 23, 18, 17 | S3 15 |
| 26 | Hard pieces | new `hard` | 1, 2 |  |
| 27 | Breaking | new `breaking` | 26, 3 | S4 6 |
| 28 | Coats that flake | `breaking/coat` | 27 | S4 22 |
| 29 | Metal that bends and tears | `soft/shell`, `breaking/metal`, `tools/real` | 18, 27 | S4 3, 7 |
| 30 | Wood that splinters | `breaking/wood` | 27, 18 |  |
| 31 | Fire and smoke | new `flow`: tiles, pressure, gas | 1, 2 | S3 14 |
| 32 | Water | `flow/water` | 31 | S3 13 |
| 33 | Sand, snow, mud | new `grains` | 1, 2 |  |
| 34 | Wet things | `flow/film`, `physics/traces` | 32, 18 | S4 20, 22 |
| 35 | Blasts, and putting fire out | `flow/blast` | 31, 32, 26 |  |
| 36 | Heat, acid, rust, ice | `physics/heat`, `breaking/change` | 31, 27, 34 | S4 18 |
| 37 | The sea, spray, foam | `flow/sea` | 32 |  |
| 38 | Particles, flocks, effects | `nodes/particles`, `nodes/effects` | 1, 2 |  |
| 39 | Land | new `land`; its kind in `field` and `render` | 5 | S3 3 |
| 40 | Rivers, roads, lakes | `land/lines` | 39 |  |
| 41 | Plants | new `plants` |  | S3 26 |
| 42 | Forests in wind | `plants/spread`, pages in `render` | 41, 39, 43 | S3 10, 12; test 5 |
| 43 | Weather and sky | new `weather` | 5 | S3 9, 14; S4 20 |
| 44 | Towns | new `town` | 39, 40, 5 |  |
| 45 | Houses | `town/house` | 44 | S4 15, 24 |
| 46 | Background people | `body/crowd`, `town/life` | 10, 13, 16, 44, 21 |  |
| 47 | Vehicles | `body/vehicle` | 17, 26, 29 |  |
| 48 | Skin | `material/skin`, `window/panels/skin.rs` | 9 | S3 17; the owner's word |
| 49 | Sounds from what happens | `sound/ring` | 8, 26, 27 | S4 23 |
| 50 | Recordings steered by motion | `sound/grains` | 49 |  |
| 51 | Rooms and distance | `sound/rooms` | 8, 2 | S3 3 |
| 52 | The film | new `film`; `window/panels/film.rs` | 7, 8, 4 | S3 24 |
| 53 | Voices, and models by choice | `sound/voice` | 15, 52 |  |
| 54 | Hard scenes and the owner's tries | shared files; `tests` | all |  |

Numbers are names, not the order. *Of others* names pieces of stage 3 (S3) and stage 4 (S4) that have to be merged first.

### Order

**Six lanes, one writer each,** because they share almost no code. When there are fewer writers than lanes, the owner's order decides: people with flesh and faces first, then creatures and what is worn, then the world with its weather, then the rest.

In each row the pieces can be built at the same time; a row may begin when the ones before it are merged, and a lane that is quicker goes ahead as soon as what its next piece needs is in.

| | People | What is soft | Made and worn | Breaking and flow | World | Base, sound, film |
| --- | --- | --- | --- | --- | --- | --- |
| 1 | 9 Bodies in | 2 Touch | 20 Garments and patterns | 6 Keys and timeline | 5 Names for millions | 1 The world of a run |
| 2 | 11 Posing by pulling | 18 The soft solver | 10 Bodies that bend | 26 Hard pieces | 39 Land | 8 Sound on the timeline |
| 3 | 15 Faces and speech | 19 Flesh | 23 Hair and fur | 31 Fire and smoke | 43 Weather and sky | 3 Marks |
| 4 | 16 Alive from the start | 21 Dressing | 24 Hair that moves | 27 Breaking | 41 Plants | 4 Rough, final, takes |
| 5 | 17 Creatures and machines | 48 Skin | 29 Metal that bends and tears | 28 Coats that flake | 40 Rivers, roads, lakes | 7 Curves, layers, strips |
| 6 | 14 Hands that hold | 22 Leather, straps, armor | 30 Wood that splinters | 32 Water | 42 Forests in wind | 49 Sounds from what happens |
| 7 | 12 Motion in | 25 Feathers, scales, quills | 33 Sand, snow, mud | 34 Wet things | 44 Towns | 50 Recordings steered by motion |
| 8 | 13 Walking and standing |  | 38 Particles, flocks, effects | 35 Blasts, and putting fire out | 45 Houses | 51 Rooms and distance |
| 9 | 46 Background people |  |  | 36 Heat, acid, rust, ice |  | 52 The film |
| 10 | 47 Vehicles |  |  | 37 The sea, spray, foam |  | 53 Voices, and models by choice |

54 comes at the very end.

- **1 is the one piece that much hangs on,** so its design gets a review of its own, which can happen while stage 4 is still being built, and it starts on the first day. What stands in the first row beside it doesn't need it. 11 on a made-up skeleton, 8 and 41 don't either, if somebody is free.
- **What decides how long the stage takes is 1, 2, 18, then 19 and 21.** They are the most work, stand on one another, and give what the owner wants first. So 18 gets its writer the day 2 is merged, and its first part (contact, without fabric) is a pull request of its own that 19 and 29 can build on.
- **Groups that end in something to try:** people without simulation (9, 10, 11, 15, 16); the window (26, 27, 28); the fire (31); a clothed person (18, 19, 20, 21); a valley in weather (39 to 43).
- 48 starts only on the owner's word. 47, 46 and the sound and film pieces after 8 come last; none of the others waits for them.
- Then the clean-up pass.

**Reviews.** One for each pull request, by a fresh Opus session. Solvers are also held to a formula, a measured number or the old app's answer, and the review runs one hard scene of the piece itself.

**Tests in the checks** stay small: a few dozen points, 32 cells a side, on the software driver. What is checked there: nothing passes through, sums of weight, push and liters, the same bytes twice and after a kill, a jump to a frame equals playing to it. Speed, hard scenes and looks are run by hand on a real card. All checks together stay under 15 minutes.

### What changes in the foundation

| Today | With stage 5 | Piece |
| --- | --- | --- |
| A world steps nodes on the processor, in one kind of pass | Families step on the card, each with its own steps, and push each other | 1 |
| The simulation's process has a quarter of the memory and no card of its own | It has a device of its own and a share of the card, gives way to the window, and says which step failed if the driver resets | 1 |
| A frame holds rows; the take is always 0; rows are cut by number | Events, levels, pushes, takes; wide rows (a tile of smoke) cut by bytes. Older runs still play | 1, 4 |
| Nothing pushes against a baked simulation; a bake inside an asset is refused | Both work | 4 |
| Frames a second are a decimal number | An exact fraction; older files convert | 1 |
| *Step Particles* and *Push Apart* | Go, when 38 is in. Scenes with them are converted | 38 |
| Distance is true only at the surface | Asked near the surface it is true, from a small grid that is made again only where a cut touched it | 2 |
| *Scatter* deals all places anew when its count changes; a change hangs on a copy's number | A second node that places by cells, with lasting names; the old one stays for the old app's scenes | 5 |
| A copy's place has 32 bits | A corner of a tile in 64 bits and an offset | 5 |
| A node doesn't say how far around it looks | It does, or says *everything* | 5 |
| Keys show on a simple timeline | The full editors, layers and strips; the action already has room for them | 6, 7 |
| A shape moves by its object, its keys or a node | Also by a run, a skeleton and a crowd; all write the same motion for blur | 10, 26 |

### What stages 3 and 4 must still leave room for

For the pieces that are being written now. Nothing has to be built for it, only not be made impossible.

| Piece | Leave room for |
| --- | --- |
| S3 3, recipes | A kind that is no list of steps (land: tiles of heights under a tree of highest and lowest); asking a recipe from a program that isn't the picture's (sound rays, contact), without shading |
| S3 10, huge scenes | Pages whose things move; a page that holds limbs, plants or baked patches by distance; a moving body placed thousands of times with its own colors; ids as two numbers, whose and which |
| S3 11, meshes | A layer of cells whose corners come anew each frame, with a fence around it that is refitted and not rebuilt; a program of our own after the fence is hit, which goes from cell to cell and looks at a field at rest; cells turned inside out are kept; shadow rays that start in the cell where the eye's ray ended; rays of the eye, the sun and the sky in passes of their own; a ray never begins at minus zero, which the owner's card refuses. **Nothing has to be turned around; on January 1, 2027 the engine lacks:** refitting (`gpu/src/rays.rs` builds its trees without `ALLOW_UPDATE`); a fence whose hits come as candidates our program looks into, since triangles are forced opaque today and the first would hide what lies behind a layer that is only grazed; boxes of our own for the fence, for slow rays and for cards without ray hardware, reaching over the whole time the shutter is open; one more number in a hit, the cell a shadow ray starts in. Rays to the sky are bounces, in one program with their shading, so the gain of a pass of their own has to be measured. For the fallback: a mesh whose points come anew each frame, with a field's facing and color on it |
| S3 12, forests | Waits for test 5 before its form is fixed. A limit on pieces for each plant, whatever its kind |
| S3 14, smoke | Sparse tiles straight from a run, with speed (for blur), warmth, soot and water; many at once; clouds and fog through the same way. The first part (pull request 259) has tiles and warmth; **speed is what is missing:** there the smoke stands still while the shutter is open |
| S3 15, hair | Hairs whose points move each frame, hang on places of a moving skin and come from a few guides on the card; flat vanes with barbs |
| S3 16, blur | Motion from a run, with shards that are born and go; the shutter reads places between frames |
| S3 13, glass | A pane lets shadow rays through, or every lamp behind a window goes dark |
| S3 17, S4 22, layers | How wet, how brittle and how well a layer holds, as numbers that can be painted; a layer of snow or soot that a table or a run writes; a layer cut by cracks of its own beside those of the ground. What a cut bares is there: a wound or a crack is one more thing taken off after *Coat Here* (DESIGN.md, *What a cut shows inside*) |
| S4 7 and 18, names | Faces and places keep their names when a thing breaks or is bent, for what hangs on them |
| S4 6, steps | A list beside the recipe (what happened to it) that the step list can show, and that is no step |
| S4 17, strokes | The same strokes comb hair, paint weights, set alight, wet and press; a stroke's place on something that moves |
| S4 23, materials | The strength table also says: stiffness, how far it stretches, damping, friction, hardness after bending, along and across the grain, kind of glass, what it burns to, how much sound it swallows in 8 bands, rough or smooth or wet to the ear |
| S4 24, library | Garments, grooms, creatures, motions, sounds and house styles as things in it, with source and licence |
| S4 25, import | All face shapes, skeletons, weights and layers of motion in an FBX are kept, also those that nothing shows yet |

### 0. Tests

*Passes if* every row of *Tests first* has its answer in the shared files, with the program, the PC and the numbers, and this file says what follows.

### 1. The world of a run

*A person can* let things of different families push each other in one run, stop it, go on, and open it years later.

The joints everyone else builds on: ticks and the exact rate; passes and each family's own steps, by island; `Give`; events, levels, pushes; the worker's device, its share of the card and short works; the performance log's columns. With it the smallest member of two families, so the joints are tried for real: balls and a floating box.

*Passes if* the old test of two zones holds with both on the card: killed at ten moments, the same bytes on the same card and driver, and with another one it goes on and says so; a push lands on the same place of a thing cut twice as fine; a third thing far away changes no byte; a box a tenth as heavy as the water floats calmly; push and weight add up; a run of stage 4's last build still plays.

### 2. Touch

The true distance near a surface, for recipes, sculpts, meshes, land and moving bodies, made again only where something changed; who is near whom; the nearest place and its facing, also for a million askers at once on the card. Cuts made during a run count at once. Too thin for the grid is found and said.

*Passes if* test a holds in the app; a cut moved under a resting thing is felt in the next pass; the answer on the card and on the processor is one.

### 3. Marks

*A person can* click where it breaks, pull an arrow for which way and how hard, say where it lands and when, and see afterward what was met.

The record of *Marks*, its three strengths, drawing them on the front or through, the forecast of an arrow, the strip; *Try Many*, which runs quick ones side by side for a goal; then small pushes in a short span; *Force It*. Grabbing things while it plays, and recording that.

*Passes if* every kind of mark of the list says met, missed or unused; a mark moves with what it hangs on; *land here* is met within the size asked for on a die, or says by how much not; no run needs a mark.

### 4. Rough, final, takes

*A person can* approve a rough run, get a final of the whole or a part, keep takes, compare them, keep some objects and run the rest again.

The table of *Rough, approved, final* as code that the families fill in; the order of families in a final; what makes an approval old; cost and room beforehand; the list of jobs; baked runs that others push against; runs inside assets; frames of many files packed. Runs out to VDB and back.

*Passes if* a final killed at any moment goes on to the same bytes; an approved run never changes by an edit, it gets marked old; a kept object stays bit for bit while the rest runs anew; a scene with 30 GB of runs saves in under a second.

### 5. Names for millions

*A person can* click one tree, stone or window out of millions, move it, change it, pin it, and keep that through every later change of the rule.

Ids as whose and which; places as tile and offset; placing by cells, where the one with the higher fixed rank stays, asked for one place at a time; records of changes by hand, waiting ones listed; a node says how far it looks; building a world tile by tile, stoppable.

*Passes if* a tile made alone equals the same tile of the whole, in any order; twice the density keeps all that stood; 1,000 changes by hand survive a new seed, and those that lost their thing are listed; a click among 60 million answers in one picture.

### 6. Keys and timeline

*A person can* key anything, see what is keyed, drag and stretch timing, loop, and never lose a change unseen.

Recording keys by itself and what that does with something never keyed; the key list; holds; the range; marks in time; the rate changed with timing kept; trails in the view that can be dragged, a dot a frame; ghosts; cameras cut and move.

*Passes if* a change to a keyed thing that isn't keyed is always shown; each act is one undo step; a changed rate keeps every moment to a tick; the old 26 entries work.

### 7. Curves, layers, strips

*A person can* shape motion by curves, stack layers of it, and string motions one after another.

The curve editor with Blender's handles and names; layers with weight; strips with blends; clean-up with an allowed error; drivers in sight.

*Passes if* a default curve never overshoots between equal keys; a layer at 0 changes nothing to the last digit; strips played equal strips baked.

### 8. Sound on the timeline

*A person can* drop in a sound or record one, see its wave, move, trim and fade it, scrub with it, mix four groups and export with the picture.

Our own mixer, one function for playing and for the file; `cpal` for the speakers, our FFmpeg for reading; loudness by presets; the thread for the speakers never waits.

*Passes if* 30 minutes with 500 sounds start within one sample of their place; what is heard is what is exported, bit for bit; pulling the headphones out stops nothing.

### 9. Bodies in

*A person can* drop in a body from a character program and have skin, face, skeleton and looks, and a newer export later without losing work.

Every shape of the face kept, what couldn't be placed is listed; our skeleton and limits laid over theirs; the field at rest, with lips, lids and fingers opened by six of its cells before it is made; the thin layer of cells with its neighbors, finer in creases, and its checks; age asked, and the clothing layer under 18. Nothing of a body goes into the repo: tests use one made by code.

*Passes if* the same points as the old app's import, within 0.01 mm, on the owner's PC; a second export keeps keys, paint and fixes; no child without the layer, by any way, a test tries all.

### 10. Bodies that bend

*A person can* see and render a body in any pose, with its pores, cuts and layers.

`walk` in the engine, as a new way for rays to meet a shape (*Bodies*): the layer bent and its fence refitted each picture, a pass each for the eye's, the sun's and the sky's rays, every material, blur; coarser cells far away. Any shape and any fabric can be bound this way, not only people. Still to be solved here: a cut made in the bent pose, carried back through the cells; a wound that gapes, where cells are doubled; joining smoothly with a shape outside the body.

*Passes if* test 19 holds in the app; no ray goes through in a million poses by chance, lips pressed to wide open; skin sharp to its pores; painting and cutting on a posed body stays with the skin; 12 bodies bend in under 2 ms a picture on the 4090.

### 11. Posing by pulling

*A person can* grab any place of the skin and pull; the rest follows within its limits; pin what must stay; see beforehand what will move.

The whole-body solver, for any number of limbs; the tint, asked of the solver itself; the wheel for the reach; why a pull stops; weight over the feet as a thing to drag; poses on a shelf, and leaning toward one; mirror, paste, in-between. Written for hands, feet, faces and recordings too.

*Passes if* test b holds in the app; going back to where one grabbed gives the pose one had; what isn't tinted keeps its numbers to the last digit; a six-legged body needs no line of code of its own.

### 12. Motion in

*A person can* bring in recorded motion, put it on any body, clean it, and fix it by pulling.

BVH and FBX; the recording never changes, all else is layers; feet found as marks and only suggested when shorter than four frames; fitted against the real ground; ready motions that may be passed on (100STYLE, CMU). Video as an option that is downloaded, by test 17.

*Passes if* test h holds in the app; hands that touched in the recording touch on the new body; a folder of takes runs in one go; each motion shows source and licence.

### 13. Walking and standing

*A person can* draw a path, say how and how fast, and get a walk over stairs and slopes that can be corrected anywhere.

Steps chosen along the path, feet planted first on the true ground, then hips, then the rest; balance; sitting, standing up, carrying; feet go with ground that moves.

*Passes if* feet slide under 3 mm on stairs, a slope and a moving floor; no joint between steps shows; the ground edited under a finished walk moves the feet.

### 14. Hands that hold

*A person can* put a hand on a thing and have it held as fits its shape and weight; toss, catch, hand over, set down, by who and when.

Places for the fingers from the thing's own field, closing, a check of strength, *hold here* painted on a prop; a catch as a mark and a small simulation of arm and trunk with the real weight; held to flying to held without a parent to set.

*Passes if* tests e and f hold in the app; the grip fits again when the thing is changed; the two balls of the stage's point 3 are caught differently with no key touched.

### 15. Faces and speech

*A person can* give a recording and its words, get the lips, drag any sound, and put a feeling on the face by picking or by pulling it.

Words and sounds on the wave, by hand first, then by a downloaded aligner; one pull for each whole mouth shape, fading into its neighbors; speech and feeling share the face; lips closed last, measured on the real lips; English and Japanese.

*Passes if* tests c and i hold in the app; one line, happy, furious and near tears, reads three ways with the sound off; a new recording keeps what was put on the old one; all without AI.

### 16. Alive from the start

*A person can* see a person breathe, blink, look and sway from the first moment, steer it with a few sliders, and hold a breath by hand.

Events planned from person, seed and time with measured rates; effort that lasts; gaze, both eyes meeting, looking away; swallowing; animals too. Hand keys win, and no hand that holds or foot that stands moves.

*Passes if* two renders are the same; any frame jumped to equals playing; a held breath is held; the owner can tell it on from off and isn't bothered by it.

### 17. Creatures and machines

*A person can* build a creature or a machine from parts with any number of limbs, bind a shape to it, and have it walk.

Parts with a kind; a skeleton by hand or found; weights painted and by themselves; tails, tentacles and hoses; pistons and struts; a chart of footfalls that changes with speed and can be pulled; the expert tools, out of sight. Hard parts only move and turn.

*Passes if* test g holds in the app; a limb added later keeps all motion; a hurt leg changes the gait; an excavator's three pistons stay joined in every pose; the old 33 and 21 entries.

### 18. The soft solver

*A person can* drop, drag, wring, tear and cut what bends, with hard things on it, and nothing passes through.

First the solver with contact, the swept check, friction and its end rule; then hard pieces in it, threads, solids of tetrahedra; then fabric behind its door (*What is worn and grown*), drawn by 10, with the finer points between its own, with a stretch limit that rises steeply, bending by material, creases that stay. Groups of points for speed come second.

*Passes if* test 1's scenes hold in it; H4, H5 and H8; the same shape from half as fine a mesh within a tenth; a pulled strap at rest stays where it is for 60 s; a step that can't be finished says so and is never taken.

### 19. Flesh

*A person can* see muscles and weight while posing, and render flesh that presses, folds and shakes as much as wanted.

Live: bulge by muscle and fixes stored from finals, by pose. Final: muscles that pull, fat, skin that slides, in one solve with the clothes, few big steps; a dial for shaking; muscle and fat by brush; *fix this pose*.

*Passes if* test 4 holds for a whole body, and the pull request says the seconds a frame; volume within 1 %; any frame's shape can be had without the run from the start; posing never waits for it.

### 20. Garments and patterns

*A person can* describe an outfit or draw its pattern, sew it, and change either way at any time.

Garment programs with settings (after GarmentCode, MIT); the drawing of patterns with seams, darts, pleats and folds; fabrics; edges, stitches and trims that ride the pattern; layers as an ordered stack; an AI program may fill the same settings, and a hand can do all it does.

*Passes if* the old app's 49 pattern entries; a seam never moves by an edit elsewhere; offsets by hand survive a change of settings; seven of ten descriptions need three pulls or fewer.

### 21. Dressing

*A person can* put it on, pull a hem longer on the body, see where it is too tight in the whole shot, and put it on someone else.

From the inside out at the first frame; room stored on the body; the check that names a spot; crossings found and freed by our own code, and *this goes outside* by a click; pins, steam and fold brushes; another body by drafting anew; grabbing a hem, which finds its setting.

*Passes if* test d holds in the app; seven layers are on in a minute; four layers tangled on purpose are free in 10 s; H6 and H9; a tight suit in a deep squat shows no gap at its hard fittings over 1 mm.

### 22. Leather, straps, armor

*A person can* draw a strap on a body, buckle, tighten and open it on cue, sew a bag, and put plates on that move as real ones.

Thick panels; buckles, eyelets, laces and rivets as exact solids with slots; the way through stored; plates from an offset of the body, each fixed, sliding, hanging or riding; a joint's limit from its armor.

*Passes if* H7; a prong holds its hole for 500 frames; no plate crosses another in any pose within the limits; rivets at rest cost nothing.

### 23. Hair and fur

*A person can* grow, comb, clump, braid, tie and cut hair or fur on anything, and change the first cut after the tenth.

Few guides, clumps as things, a stack of layers; partings that nothing crosses; a cut as section, direction, angle and line; brows and lashes; density and width by brush; styles in the library. It hangs on any surface, so a body isn't needed to start.

*Passes if* a layered short cut can be made, and one layer's length changed later with the rest kept; a comb stroke over 100,000 hairs keeps up with the hand; lengths stay; no hair goes into the skin; the old 34 entries.

### 24. Hair that moves

*A person can* see hair fall, blow, get wet and come to rest as it was combed.

Guides in a rod solver, drawn hairs take the guides' forces; hats and ties; short hair keeps its shape; fingers through it.

*Passes if* a combed style doesn't sag when the run begins; hair never ends inside a shoulder; final and rough fall the same way; 100,000 drawn hairs in a few milliseconds on the 4090.

### 25. Feathers, scales, quills

*A person can* cover a creature, shape a feather from its two edges or a photo, ruffle it, and fold a wing by one value.

Lasting roots and directions painted on the skin; feathers pushed apart all at once, pair by pair, without an order or stand-ins; wrist and finger drive the flight feathers; scales on hinges, tiny ones in the material, stone hide with cracks. The rules that keep us out of others' patents are in the picks' section 5 and are read first.

*Passes if* test 16 holds in the app; no barb is taken away to hide a crossing; what still crosses is shown; a scale stretches no more than it may.

### 26. Hard pieces

*A person can* drop, stack, roll and join hard things, with their weight from what they are made of.

The old solver, on the card; contact with true shapes, more points for flat faces; the swept check for what is fast; joints with limits and motors; sleep, and waking by touch; objects at rest become scenery; drop and settle as a tool for building scenes.

*Passes if* a stack of 30; 100 times heavier on light; a slope by its friction within a degree; round things stop; 10,000 pieces at rest cost nothing; a bar at 80 m/s passes through no plate.

### 27. Breaking

*A person can* let it break or not with one switch, draw where, hit it as hard as wanted, and take one hit back out.

The list beside the recipe; three kinds of glass by their numbers, stone, plaster, brick; weak places; what holds it up; inserts such as bars; chips and dust born moving; what hung on it stays on its shard; pieces broken again.

*Passes if* test 9's cracks hold in the app; whole parts stay bit for bit; the two sides of a crack are one surface; 400 shards draw in no more than twice the whole pane's time; more speed gives more cracks; H1.

### 28. Coats that flake

*A person can* paint a window, break it, see the paint lift and fall at the edges, and repaint it afterward.

Two numbers that can be painted, how brittle and how well it holds; lines of its own near the ground's cracks; lifting, curling, falling as small sheets; dots when tiny.

*Passes if* the stage's first point: blind, the owner can't name the frame in which a flake is born; repainting shows on all shards and flakes.

### 29. Metal that bends and tears

*A person can* dent, fold and rip metal, by hand with claw, sword, mace, fist and branch, or by what hits it.

Shells that keep bend and stretch and get harder; rips along moved lines; the result as a bend of the recipe; *for real* as a switch on stage 4's brushes, with the hitter's strength apart from the metal's.

*Passes if* the steel slug and ram within 25 % of what was measured; the same dent from another mesh; paint and bevels sit right on the dent; H2, one claw mark taken out again.

### 30. Wood that splinters

*A person can* snap, split and splinter wood along its grain.

Long cells by the grain of the material; fiber threads only where it bends too far; drawn splinters far off.

*Passes if* H3; a board splits along, not across; a house has no threads until something bends.

### 31. Fire and smoke

*A person can* light anything with a click and see it burn by what it is; fill a room with smoke; approve, and get a final that follows.

Sparse tiles that follow the matter, several sizes; the pressure solver of test 2; fuel with its own heat, soot and color; oxygen and water vapor; held loosely in the final; burning by material, what is burnt stays burnt; the one wind blows in it.

*Passes if* the small and the big fire of the tests within their limits, in the app; a 2 m fire plays live when rough; a closed room starves it; heat adds up; the stage's second point.

### 32. Water

*A person can* pour by the liter, fill a glass or a lake, drop things in, and use honey as well as water.

Particles on the same tiles; the surface as a shape of ours; walls, things that float, sleep when calm; thick liquids; the final of test 6.

*Passes if* test 6 holds in the app; liters within 1 % after a minute; a calm glass is still; H11 up to the table's edge; nothing leaks through a wall thinner than a cell.

### 33. Sand, snow, mud

*A person can* pour sand, walk through snow, get stuck in mud.

Large steps with forces carried over at rest; a law for each; drawn grains that ride along; the tile under a foot; prints as traces; wetness changes the law; gravel is stones. Melting turns snow into our water. The one patented law stays out (picks, section 4).

*Passes if* test 7 holds in the app; the old app's gates for snow; a heap rests for a minute without creeping; a print stays after the run and can be edited; H14.

### 34. Wet things

*A person can* pour water over a face, a wall or a cloak and see it run, soak, drip and dry.

The one amount of *Traces*; the film on a moving surface; soaking, weight and drying by material; cloth in water by test 8; snow, mud and soot that stick.

*Passes if* test 8 holds in the app; liters kept through every change of form; a soaked cloak is heavier and darker; H16.

### 35. Blasts, and putting fire out

*A person can* put down one mark for an explosion, and put out a fire with a hose.

A wave by formula that arrives later farther off and weaker behind walls, pushing once; the fireball in the gas solver, swelling in cubic meters; in a closed room the gas does the pushing; dust; drops that cool, turn to steam and push the air away.

*Passes if* tests 13 and 14 hold in the app; a finer final is no bigger; H15.

### 36. Heat, acid, rust, ice

*A person can* melt, burn through, corrode, freeze and frost a part, by what it is made of.

Heat that flows in things; the old app's torch, acid, jet, pour, rust, ice, as changes in the same list as breaks; glow with warmth.

*Passes if* the old 14 entries; a weight that melts is there as liquid; each change can be taken out again.

### 37. The sea, spray, foam

*A person can* set a sea by its wind, sail through it, and have spray and foam come after.

The endless formula; full water where something happens, by itself; between them a layer of waves that carries the wake out; spray that is real water, mist that is vapor, foam made anew without the run; beaches; the better of test 18.

*Passes if* test 15 holds in the app; two boats feel each other; foam's look changes without a run; H13.

### 38. Particles, flocks, effects

*A person can* send sparks from any thing or hit, steer them by forces that can be seen, have birds flock, and set up a portal or lightning.

Sources, forces and ends as nodes, also own ones; flocks; the ready effects as node groups that can be opened.

*Passes if* ids hold for life; a million sparks rough play live; a wall stops wind; the old 22 and 14 entries.

### 39. Land

*A person can* raise a mountain, wear it down, cut a cave in, and walk from a pebble to the far range.

Heights as a kind; the old wearing solver, once, coarse, saved; fine relief by test j or the formula; strokes before and after; cliffs and arches as solids; real land by download; masks that plants, paint and snow read. A changed mountain leaves the rest as it is, unless the person lets it settle anew.

*Passes if* test 11 holds in the app; no seam between tiles; a stroke survives a new solve; the same land on every card; land saved with an older build opens the same; the old 36 entries.

### 40. Rivers, roads, lakes

*A person can* drag a river or a road by its curve and have land, banks and crossings follow.

Curves with width, flow and level, found by the solve or drawn; lakes; beds; ways that look for the gentle slope; the old bed leaves no trace.

*Passes if* water never runs uphill; a moved river leaves the land as if it had never been elsewhere; two roads cross closed.

### 41. Plants

*A person can* grow a tree, prune and bend it by hand, age it, and keep that while its settings change; climb ivy over a wall.

The old grower's rules, with a name for each bud; the skeleton saved; wood as round tapering curves, leaves as real outlines; roots, moss, litter, dead wood; own leaves from a photo; clumps shared.

*Passes if* a change by hand stays on its branch through another age and density; a tree from an older build is the same; leaves hold at a hand's width; the old entries for growing.

### 42. Forests in wind

*A person can* cover land by paint and by rule, fly from a leaf to the whole valley, and see it all move in one wind.

Who grows where, from the saved maps; large ones saved, small ones by tile; what a page holds by distance; swaying read from a few coarse maps of the past wind; what is touched bends by the soft solver; years that pass, as a button.

*Passes if* test 5's numbers in the app; no edge of a tile shows; a frame jumped to equals playing; a far forest is as bright as the full one within 2 %; the old 41 entries with 41.

### 43. Weather and sky

*A person can* set the hour, draw clouds, let it rain or snow with keys, and have all things get wet or white by themselves.

The one wind, gusts, shelter; the sky; clouds from a painted map, one hero cloud simulated or sculpted; drops by place, seed and time, a haze far off, a bit stronger than real with a slider; the table for wet and snow, a table for each ground; drifts; lightning; fog in valleys. Cloth, hair and plants read its wind when they come.

*Passes if* nothing falls under a roof, a moving one too; snow within 5 % of stepping it, wetness within 5 % once it is checked as it dries; a storm of 12 days opens at any hour at once; the camera's shutter makes the streak.

### 44. Towns

*A person can* lay out a village by a few choices or by hand, then tweak every street and plot, and it stays.

The saved table of streets, plots and houses with lasting names; a rule shows what it would add, change and drop, and waits for *Apply*; frozen parts; land levelled under what stands; what couldn't be placed is said.

*Passes if* opening never runs a rule; a house added changes no other; a pinned street survives every rule; each door can be walked to.

### 45. Houses

*A person can* draw a house's outline, get one that could stand, change any opening or beam, go in, and let it age.

A record for each house, its pieces made when something can see them; the first style, timber frames and steep roofs with every load carried; rooms, stairs, furniture, hearths and lamps; ruins; styles as files.

*Passes if* a window changed by hand stays through a wider wall, or is listed; 8,500 houses are tens of MB; near pieces come in time for a flight; no two neighbors look alike; the old 19 entries.

### 46. Background people

*A person can* fill a street by the hour, send one person another way, take one out as a full character, and make a plain person by sliders.

The pool of moving bodies; each person's day as a function of time, with the lamps they light; stepping aside worked out once a shot and saved; a simple creator on a free body (Anny, CC0 data); cheap clothes; animals and carts.

*Passes if* test 10 holds in the app; any hour can be jumped to; changes hang on the person and not on a number; all children are clothed at every distance; H19.

### 47. Vehicles

*A person can* drive a car, a cart or a tank along a path, over ground that shakes it, and wreck it.

Wheels, tracks, suspension, steering as parts of a machine; driven by a path or by hand, then let go to physics.

*Passes if* wheels never slide unless they should; a wreck starts with the speed it had; the old 9 entries.

### 48. Skin

*A person can* set a person's skin in one place, from a scan or by hand.

The three old tools in one; light that walks through it, as the owner liked it; spots, moles, wrinkles that move, sweat; eyes, teeth, lips. Parked until the owner says go.

*Passes if* the owner picks it blind over the old one; the view keeps its color; the old 20 entries.

### 49. Sounds from what happens

*A person can* hear what hits, breaks and rolls without doing anything, and change one sound by hand.

How a shape rings, once for each shape and material; a recorded tick; shards from ready sets; crowds of hits as one layer; loudness by energy; changes hang on events.

*Passes if* the owner knows glass, steel and wood by ear; the same scene gives the same sound; a muted hit stays mute after a new run.

### 50. Recordings steered by motion

*A person can* hear cloth, steps, water, fire and wind that go with the picture, from real recordings.

A small library free of rights, and the person's own recordings cut by the app; chosen by the run's levels; bubbles for pours; a formula for swings.

*Passes if* no recording comes twice in a row; a step fits shoe, floor and weight; blind, steered beats looped, else the simpler one stays.

### 51. Rooms and distance

*A person can* hear the room, the wall between and the distance, and a voice from behind.

Our own rays through the true shapes; first echoes exact, the rest as energy in 8 bands; the same each time. Steam Audio (Apache-2.0) is the way back if this takes too long.

*Passes if* test l holds in the app; one public room within 10 %; the echo changes as the camera goes through a door.

### 52. The film

*A person can* string shots into a film, trim, swap takes, and go into a shot and back.

The document; one row that closes its gaps, all else hangs on shots; the best picture there is, marked if old; cuts, fades, wipes; titles and subtitles; stems; a file for other editors (OTIO) with clips.

*Passes if* a shot cut out moves no sound off its shot; what loses its place is put aside and listed; it plays over cuts at 4K without a stop; the old 21 entries.

### 53. Voices, and models by choice

*A person can* record takes of a line, choose, clean, make a creature of a voice, and have lines read for background people.

Takes first; effects of our own; as separate downloads, off until asked and each with its terms shown: changing a voice, reading text, painting a texture from words. A voice of a real person only with their yes, which the app asks for.

*Passes if* a line's new take keeps lips and place; everything else of the app runs with none of them installed; the old 31 entries for room, voices and textures with 51.

### 54. Hard scenes and the owner's tries

H1 to H20 at full size on the owner's PC, the old app's list gone through once more, and the five points at the top.

*Passes if* the owner says so.

## What this stage settles of DECISIONS.md

Nothing that is open there today. New ones are written in by the piece that settles them, first of all: how moving fabric is held, how bodies are drawn, and the exact rate of frames.

## For the owner

Work doesn't wait for these but where it says so. The default is built until they say otherwise.

| Question | Default |
| --- | --- |
| Moving cloth, leather and the vanes of feathers | Drawn from their field by `walk`, with no triangles in the picture, if test 19 holds. Else thin triangle sheets, and that is asked first. Chosen for the owner, not by the owner |
| Bodies while they bend | The same: `walk`, and skin triangles only as the fallback, asked first. Chosen for the owner, not by the owner |
| Cloth and footsteps from real recordings, or worked out from nothing? | Recordings, steered by the motion |
| The film: one row of shots that closes its gaps, or free rows? | One row |
| A mountain is reshaped after its rivers were made: does the rest of the valley stay? | It stays; a button lets all settle anew |
| Rain as strong as a camera sees it? | A bit stronger, with a slider |
| Motion from video needs a model of NVIDIA or Meta with terms of its own | An option, off until somebody accepts the terms |
| First languages of lip sync | English and Japanese |
| A patent lawyer before the first public release with feather tools | Yes, then and not now |

Found out by trying a build, and not asked: how far a plain pull on a body reaches, how lively people are at rest, how loosely a final follows.

## What could prove this wrong

| If | Then |
| --- | --- |
| `walk` is too slow, leaks or eats too much memory on a real body or a real garment (test 19) | Skin triangles for bodies, thin sheets for cloth, whichever failed, after asking the owner. Behind the door nothing else changes |
| Whole-body flesh takes more than a few seconds a frame (test 4). **The biggest risk** | Coarser flesh with the live skin's detail on top; flesh only where something presses or is seen; finals over night. Posing is not touched by it |
| Contact without a barrier doesn't hold in single precision (tests 1, 3) | Doubles for the swept check alone; then ZOZO's contact, which is known to hold so |
| Pressure rounds grow with size (test 2) | No final above 8 million cells until it is solved; 32 and 37 wait, smoke and small fires don't |
| Water or cloth doesn't follow its rough run (tests 6, 12) | The rough run is played finer from the start, and the final differs only in small things; water deep inside is the rough one's |
| Forests are too slow with the engine's own rays (test 5) | The camera's leaves are drawn, rays serve light; fewer moving limbs |
| A final of one family after the other shows gaps where two touch | Those two are solved together for the spot and the span in which they touch |
| The joints of 1 are wrong | Found by the floating box and the two families in its own pull request, before six pieces stand on them. That is why it is reviewed as a design first |
| Large steps for sand fail (test 7) | The old app's small steps, and a final that only draws more grains |
| Posed bodies look stiff (test b) | A shelf of good poses to lean on; then a small network of our own, trained on free motion, that only leans |
| A walk made by a chart looks like a toy (test g) | The chart is a start that is pulled by hand, and recordings of one's own come in by 12 |
| Somebody's patent reads on a tool | Each pick names how ours differs. The piece says so in its pull request, and the owner hears of it before a release |
| 55 pieces are too many at once | Each group ends in something that can be tried, and the last ones can go after the launch if the owner says so |

## Not known, and said so

- `walk` was measured on a made-up arm and a made-up cloth of 1 mm in one plain material. In the cloud 1 ray in 42 million went through, and why isn't known.
- No speed of our own exists for the contact, flesh, fabric, water, sand or forests of this plan.
- How close a fine liquid or cloth stays to its rough run has not been published by anyone we found.
- Two papers wait to be read before 18 and 19: a multigrid solver for contact (arXiv 2612.25334) and padded fabrics (arXiv 2612.25751).
- What sounds right was not heard by anyone for this plan. The owner's ear decides.
