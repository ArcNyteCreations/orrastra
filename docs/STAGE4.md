# Stage 4, making things: design and split

What stage 4 builds, how, in which pieces, and how we know each is done. [DESIGN.md](DESIGN.md) says how things are now. A piece that is
finished moves its part of this file there, shortened to what is true, and takes it out here. When the stage is over this file goes.

Nothing of this is built yet, and no tool is started before the parts of stage 3 it needs are merged (*The pieces* names them for each). Only piece 0, the tests, does not wait.

The stage passes when (the plan, section 7), the owner trying it in the program:

1. they reshape a cube and say it answers
2. a sci-fi panel with about 50 cuts is made clearly faster than with BoxCutter and MESHmachine, with edges as clean
3. they paint the plan's window: spray paint, then fingerprints. That it shatters and its paint flakes is stage 5's check

**This is the first build the owner will judge** (December 31, 2026: "I am more interested in testing it after stage 4"). So what 1 and 2 need is built first, and is a build of its own that can be tried while the rest goes on (*Order*).

**Where it comes from.** The plan, section 6; the owner's words of December 30 and 31, 2026; the lists of small details (`orrastra/tool-details/`); the research on pulling points (`orrastra/point-pulling/00-START-HERE.md`); the cutting test of stage 1; the notes on the old app. All in the project's shared files.

**What the owner has settled,** and this file only carries out:

- Shapes stay fields. Points, edges and faces are handles on the solid. Turning things into polygons is allowed, but is not what the tool is about.
- Building with points and faces stands beside pushing and cutting.
- The bar for cutting is BoxCutter and MESHmachine. The first drag has to feel right, and so does the moment after letting go.
- Everything works by hand, with AI switched off.
- Setting origins, the 3D cursor and snapping were named by the owner.
- Slot, Panel Line, Plug and Loop Cut belong to the cutter, each with its own key if it had one. Parts, recipes, bevels, paint layers and masks stay. Few brushes in sight, all within reach.
- One base material for each object, plus finishes, plus layers with thickness. The simple panel and the nodes are the same thing.
- Six choices about pulling points (*Pulling*, below).

**Words, as this file uses them.** A *piece* is one pull request of this stage. *Step*, *seam*, *recipe* and *face* are those of [WORDS.md](WORDS.md). A *handle* is a point, an edge or a face that can be grabbed. A *cage* is a solid made of stored points, edges and flat faces. A *stroke* is one press of the brush until it is let go. *Tiles* are `field`'s small blocks of stored distances. A *swatch* is stage 3's worked-out patch of a material. A name that gets into the code gets its line in WORDS.md with the piece that brings it.

## The choices

### The hand

- **The solid itself moves, from the first pixel.** No outline that stands in, no coarse version that is swapped later. What the view shows in a drag is the recipe with the new numbers; only a bevel that was held back may take until the hand rests to grow back; it shrinks at once (*Seams*). The bar is the cutting test's: **at 3840 x 2160 the picture that shows the change comes at most 25 ms after the hand,** in the drag and at the moment of letting go.
- **One way from the hand to the picture.** A tool gives its whole command anew at each move (DESIGN.md, *Picking and tools*), the scene changes, the nodes work out the recipe, the view draws it. The cutting test measured only the last part, because it had no scene and no nodes. Test 1 measures the whole way. Its first half is measured (1a): **50 steps pass, but for a near miss in the hall; 500 don't yet.** The command, the scene and the journal take 0.1 to 0.3 ms together; the time goes into the nodes and into the view's look at every object.
- **The 25 ms are divided,** so that a miss has an owner: the command and the scene 1, the nodes 3, the hand-over to the view 1, the view 18; 2 stay free. The bar counts in *Solid*, which works out every pixel while things move (STAGE3.md, *One engine, one path*). In the full picture the edge of a cut may be a quarter as fine while the hand moves, and piece 1 says so on screen.
- **What 1a asks of the foundation,** before 1b is run: a thread goes on with the node it has just made ready, instead of a new job for every node of a chain (tried on a copy: 18.0 to 4.4 ms in the middle for 500 steps); old results are cleared in small portions or when the hand rests, not all at once with the engine locked (4 to 6 ms, about every 20th move; clearing them whenever nothing was under way helped little); the view keeps its parts for objects that did not change, instead of going through all of them twice a move (3 to 4 ms each time in the hall). Small portions and the view's part are not tried.
- **What follows from a miss.** If scene and nodes are too slow, the tool also hands the numbers of the step it holds to the view, and the scene follows. For 500 steps in a full scene this is needed: they stayed over 5 ms with every cure tried. So piece 1 builds it. If the drawing alone takes it all, that way out is no help: then only the cells the moved step touches are made ready before the picture, the rest after it; then shadows of what moves are left out in the drag; then fewer solids go into a cell. The cutting test's worst, 21 to 23 ms, was turning the view close up on 50 crowded cuts. Turning needs no scene and no nodes, but it shows how little room the view has there.
- **The third clock learns to measure this.** Today it ends with the first picture after an input, whatever that shows (DESIGN.md, *Measuring the window*). Piece 1 makes it end with the first picture that shows the changed shape, and the speed trial gets a drag of each kind.
- **What lights up is what a press takes.** Hover, click and drag use one list, as in stage 2, now with parts in it.
- **There is no edit mode.** With *Select*, a drag on a picked object moves it, as the plan says. *Shape* is a tool like Move: while it is active, or while its key is held, points, edges and faces of what is under the pointer light up and a drag pulls them. Tapping the key makes it stay, holding it lends it for a moment (S-118). The plan said "no separate mode to enter: come close", but also that a plain drag moves the object, and one drag can't do both. **The owner chose (December 31, 2026): they light up only with *Shape* on.** Everything else goes on working meanwhile: other objects can be picked, the step list and the cutter are there, and nothing is entered or left. Keys 1, 2 and 3 narrow it to points, edges or faces; they show collections today (`core/src/commands/hiding.rs`), and go on doing so while *Shape* is not the tool.
- **Never more than two keys held.** *Shape* is tapped on for longer work, the fold is turned by a tap during the drag, and snapping can be switched on to stay. That leaves the key for giving, with Shift or Ctrl.
- **A tool is one drag, one undo step, one line in the list of steps,** with its numbers at the pointer and in *Adjust Last Operation*. Typing works at any moment. Escape and the right button give back exactly what was there, including the thing a tool had just made. The cutting test took a right click as a yes; that changes.
- **The strip.** Each tool's settings stand in a small strip beside what it works on, a control for each, with its key written on it. It gets out of the way of the hand and comes back on a click on the finished cut. So no key has to be remembered, and none is taken away.
- **The ring.** A press of the cutter's key opens a ring at the pointer: the outlines, and the last three things used. The same ring serves brushes and Add. Everything in it is a command of the one list, so search and scripts have it too.
- **What a tool remembers:** its settings, for the next time, on this PC. Never a mirror or a pattern: those would surprise.

### Steps

- **An object is one list of steps, and hand edits are steps in it.** A cut, a pulled face, a bevel, a pattern, a mirror, a sculpt: each is a node of the object's own group, so the list, the node editor and a script show the same thing. There are no hidden cutter objects. An object used as a cutter stays an object, and the step says which.
- **A step never points at a number, always at a name:** the face, edge or point, by the steps that made it, with where it was last (STAGE2.md, *What must be right in the first file*). When an earlier change takes that away, the step stops, turns red where it was, and offers *Attach Again*. All others go on. Nothing is attached to something else by a guess.
- **A cut hangs on the face it was drawn on,** and goes where the face goes, keeping its shape and size. A switch makes it stay put in the object instead.
- **What was joined on after a cut is not cut.** *Keep Last* on a step lets it stay at the end, and a step can be limited to some of the steps before it.
- **Through is a word, not a big number.** So is *up to this face*, and both still hold when the part gets thicker.
- **Order can be changed by dragging.** A move that would break something says what, before it happens.
- **Old steps stay cheap.** Moving a cut in the middle of 500 steps costs what the cells near it cost, not the list.

### Seams: a bevel belongs to an edge

Today a seam rounds wherever two surfaces are near each other. That is why a wall thinner than 0.6 of the later cut's round disappears over its whole height (open in DECISIONS.md), and why things swell that only pass close by. The rule from here on:

- **A seam acts only where two surfaces really meet.** For a place near a seam: walk to the edge the two faces make. If there is none, nothing is rounded.
- **It is held back where a wall is too thin for it.** Put a ball of the size asked for into the material, touching both faces. Another face holds it back only if it stands *across from* the edge, as the far side of a wall does: when it leans less than 45 degrees out of square to the edge it doesn't count at all, and from there its say grows until it is full for a face that runs along the edge (the limit it sets is divided by 1 - min(1, sin(angle between edge and face) / sin 45)). So the face an edge ends in doesn't count, slanted or not, and a bevel keeps its size to its end.
- **The owner chose this (December 31, 2026):** the wall stays, and the bevel gets smaller there.
- **The size is that of a true ball at every angle.** Today's formula gives the radius asked for only where the faces are square to each other: asked for 4 mm, it gives 9 to 10 at 120 degrees and 92 at 160. The new seam puts the angle in.
- **The edge is that of the step; the room is that of the finished part.** Which edge there is follows from the steps up to the seam's own. How big it may be is asked of all faces near it, those of later cuts too, all of them sharp. So two beveled cuts side by side each get half the wall, whichever was made first. Asked only of the part as the step found it, a wall of 0.5 mm lost 2.09 mm of its height. What a step was limited to (its *scope*) limits its seam as well, and *Keep Last* changes nothing in it.
- **It reaches back at most two sizes** along the faces. Where a hole just breaks through the wall of a slot the two meet in a blade; without this the seam eats 8 to 12 mm of it on each side, with it 2.8 to 4.5.
- **Sizes are kept along each edge,** not worked out at every look: that costs 31 to 141 times as many questions (1,300 to 8,300 at a place among 50 crowded cuts, against 57). One pair of faces for each step in each cell, the cheaper way, is ruled out: it was more than 0.05 mm off at 2 to 7.5% of the places, and tears show. **A throwaway program has shown that this is quick, and right but for nine of 30,310 places, not all explained** (`orrastra/modeling/experiments/seams-quick/ANSWER.md`; on a processor, nothing on a card yet). How:
  - *An edge* is where two faces of two steps meet in the finished part. It has no formula in general (a round hole in a slanted face, two rounds crossing), but its sizes come **straight from the faces, as straight pieces with a beginning and an end.** On a straight edge the ball beside a flat face grows evenly and its touching spot moves on a straight line; where that line enters and leaves the finished skin, a piece begins and ends. Curved edges are split until a straight piece is within 0.01 mm. Sizes at even steps won't do, however close: they were up to 1.6 mm off where the size jumps. A cell lists the pieces near it.
  - **Made once, on the processor, and read by both:** the `Gauge` and the card read the same table. Two programs that each work it out would not agree on a hit.
  - **In a drag** all sizes are exact in every picture, the neighbors' too; nothing catches up later. Each pair of solids keeps the balls it depends on, and only pairs the moved step touches, before or after the move, are made again. The kept table was the same, bit for bit, as one made from nothing in all 800 checked moves. In eight parts of 50 crowded cuts, on four 2.3 GHz cloud threads, that takes 0.20 to 1.40 ms in the middle, by part, and 0.5 to 1.9 in 99 of 100 moves; the review's runs had 2.2 to 2.3 over all parts, the hardest part 2.5. It needs all four threads: on one it is 0.6 to 4.3 in the middle and 1.6 to 6.2 in 99 of 100, and in the app the nodes and the view want threads at the same moment. A whole part anew takes 4 to 12 ms on one. **Not in these times:** bringing the changed pieces to the card, up to about 2,000 a move, and the cells' lists of the pieces near them. All of it counts in the nodes' 3 ms of *The hand*, but for the bringing, which is the view's; whether it fits beside the nodes' own work is not measured. Moves were 1.2 mm; a fast hand, 10 mm a picture, is untried.
  - One table for a shape and all its copies, but a copy that meets its neighbor gets its own. Sizes are measured in the space the seam's step is in, so before a bend that comes after it.
- **For something joined on it is the same rule in the air.** There the round adds material, so the ball has to fit in the air, and what counts against it is the far side of a gap. A thin gap beside a joined rib stays open, as a thin wall beside a cut stays up.
- **A shape without faces** (a sculpt, a mesh brought in, a soft cage, a relief, a `Smooth` join) counts as one side, known by its value and its slope at a place, and is asked itself whether its other side is too near.
- **Corners where three meet are a case of their own.** Where all three edges are rounded, one ball stands in the corner, worked out from the three faces together; for chamfers a flat triangle. Where only two are rounded, each round runs out to the end at its full size.
- **The upright edge between two cuts belongs to the later one,** as the edge of a step does. So with a bevel of 1 and one of 4 the order shows over the whole height of that edge and at its ends, by up to 1.24 mm where the faces are square to each other and more where the edge is sharper (2.1 was the most seen), and it is meant to: the last word is the person's, and that edge can be picked and given a size of its own. Letting the larger size own it is no way out, because then a pocket cut without a bevel would get its sharp edges rounded by the slot beside it.
- **Everywhere else, which was made first must not show:** for cuts with equal sizes, and for how seams meet. In the trial it doesn't for walls, crossings and corners of three square faces; it does by up to 0.03 mm where four or five leaning faces meet. So wherever two or more seams act on one place they are taken **by the size asked for, the largest first, and by the step's lasting id where those are the same:** never by the place in the list, by the size left after holding back (it changes along the edge) or by a title a person can type. An id is itself given in the order of making, so between equal sizes this hides only a moved step; how much is left then is a row below. Whether the shape is *right* has not been tried. One size dragged past the other moved the surface by 0.004 mm in the simplest case, three square faces.
- **What piece 4's first program has to answer,** on a processor and then on the card, with leave. The last column is the processor's; the card's is owed:

  | Question | Passes | On a processor |
  | --- | --- | --- |
  | Seams that meet, against a ball rolled along all the edges at once, worked out slowly as the truth: sizes 1 and 4, round against flat, four and five faces | within 0.05 mm | **Not yet.** Equal sizes, two or three cuts: 5 of 816 places over, by up to 0.34. Three leaning faces: 3 of 156, by up to 0.13; four and five: 13 of 132, by up to 0.36. Sizes 1 and 4: not tried against a ball |
  | The same cuts, equal sizes, made in another order, four and five leaning faces too | within 0.05 mm | **Not yet.** Three faces and the floor hold; with four, five or leaning boxes 1 to 2% of the places are over, by up to 0.8. With sizes 1 and 4 half the places differ (613 of 1,200, by up to 2.1): 571 beside the edge of the two cuts, 41 at its ends, as meant, and one elsewhere, by 0.19 |
  | One size dragged past the other, 3.99 to 4.01, in crowded parts | the surface moves by at most 0.05 mm | **Nearly.** 3 of 2,400 places over, by up to 0.48 |
  | Sizes read from the edges, against sizes worked out at the place; also where the reaches of two edges meet (two spots equally near, on edges with different sizes), at an edge that a cut splits, where a size jumps (what does the round look like there?), at the start of a wall, on copies and below a bend | within 0.05 mm, no tear in the picture, no ray through | Sizes: 9 of 30,310 places over, by up to 3 mm, some of them the slow way's own faults. **Tears are left:** 52 in 160,000 places near edges, 7 where a ray can meet them; at steps 2.5 times shorter 12 of 7,657 rays go through, in three of the eight parts as deep as 0.6 to 1.0 mm, which shows in a picture. Copies and bends: not tried |
  | A hole dragged toward a slot with a round of 4, walls of 2 to 0.1 mm, in the drag itself; and on until it crosses the slot, the hole being the earlier step, so that the upright edge is born under the hand and belongs to the slot | the wall loses at most 0.05 mm, and the new edge has its size at once, within 0.05 mm | **Yes.** Walls down to 0.02 mm lose nothing, the edge has its size at once, in either order |
  | A cut dragged among 50 | the held step's edges, those it makes, splits or uncovers, and its neighbors' limits in 2 ms, all exact 100 ms after the hand rests | **Nearly.** By part 0.5 to 1.9 ms in 99 of 100 moves here, up to 2.5 in the review's runs, on four threads, without the card's half. All exact in the drag |

  **So the way to the sizes is found; putting the rounds together is not.** Before the app gets any of it: the reader as a program for the card, checked against the one on the processor, then one run on the 4090 at 4K; and corners of four and more leaning faces, where the rounds are wrong most often.
- **All cases at 4K on the 4090, sizes still worked out anew by the card:** turning the view waited 31.2 ms at worst, 28.4 with the old rule and 28.2 with the program unchanged. Changing a cut among 50 crowded ones waited 51 to 146 ms, 3 to 25 with the old: the sizes took 16 to 29 ms of every picture. That is the work the processor would take over. A picture may take 8.3 ms for a wait of 25, and the old rule needs 6.5 to 8.3 of them close up.
- **The first run on the 4090** (one pair a step and cell, the form with tears, so a lead for speed only): on the hardest case, turning the view close up on 50 crowded cuts, the picture trails the hand by 29.6 ms with the new rule and 29.1 with the old. Reading stored sizes costs next to nothing there. But **both are over the 25 ms,** and the old one had 21 to 23 in the cutting test; why is not known yet, so nothing here says that it keeps up. All sizes worked out anew took 31 ms on the card.
- **A long function, such as a solid's value, is called from one place inside a loop** and never copied out many times: the trial's program took 20.5 s to get ready on the 4090, against 2.4 for the old one. How long a program takes to get ready is measured on a real card before it goes in.

- **Tried** on a processor, on made-up parts (test 2; `orrastra/modeling/experiments/seams-and-handles.md`, rounds of 4 mm):
  - Single walls between a slot and a hole keep their whole height from 8 to 0.02 mm, in either order, round and flat. Today one of 2 mm or less is gone.
  - A wall whose far side leans by 30, 45 or 60 degrees either way loses at most 0.005 mm, the step it was measured in (walls of 2 and 0.5 mm, `leaning_wall.py`). The form before this one lost up to 0.3 there, and 0.55 in the review's trial.
  - Rounds that were right before are the same: none of 240,000 places is off by 0.001 mm. Of flat bevels 47 of 240,000 are, by up to 0.23 mm, all at the floor of a pocket shallower than its bevel.
  - An end slanted at 45 degrees or more keeps the full size to 0.25 mm before the end. At 30 degrees the round is 1.0 mm there, 1 mm from the end, and at 10 degrees 0.12 (`seams/out/walls.txt`): that is a wedge getting thin.
  - Eight parts of 50 crowded cuts: 10 of 9,600 middles of walls still go, all in parts with leaning faces. Today it is 52. Later the trial turned out to miss very thin walls and some rounds of joined things; mended it loses 14, and the program with sizes along edges 8.
  - A ray at full steps slips through a few slivers up to 0.04 mm deep, 0 to 5 rays of 140 to 740; at steps 2.5 times shorter none. So near a seam a ray's steps are shortened, and piece 4 finds by how much.
- **Known to be left:** the order of two cuts with unlike sizes, as said above; the 10 walls above and the ends under 45 degrees; a shape known by one value, where the round comes out too big near its own corners, as today. In the air, up to several millimeters from the surface, the value jumps where two sizes meet: away from the seam's reach it is the sharp one less the most that a seam can add.
- **Not tried:** sizes along edges on the card; curved faces other than a hole; the seams with a profile. **If the card can't read sizes along edges without tears,** a wall is only promised where there is one cut beside it, and the strip warns about the other.
- **A round that is held back shows where:** the stretch of the edge is marked while the step is picked, and a click on it says to what size. One number in the strip can't say it for an edge that is thin in one place.
- **Nearness stays as a choice,** because a soft join between two shapes that almost touch is something people want: `Smooth` always acts that way, and so does each step of a scene saved before, which has to look as it did and so keeps the old formula too. Cuts and bevels made by hand from now on go by the edge.
- **The typed number is kept.** Where the shape holds it back, the strip says "limited to 1.2 mm in 1 place", and it comes back when there is room. A switch lets a bevel roll over the next face instead.
- **What the number means:** the radius for a round, the way back along each face for a chamfer. Two sizes, an angle and a profile are there, and a size that changes along the edge.
- **Three places for a bevel:** on the seam of a step (what the cutter sets), on edges picked by hand (a step of its own, one step for a whole pick), and one small bevel on everything, a setting of the object. They work in this order.
- **Faces that lie flush leave nothing behind.** A cut's side less than a thousandth of a millimeter from a face is taken as on it, unless the number was typed. What the cutter adds past a face is its own business and is never shown as size.

### Pulling

The research's ladder: **change as little as the pull needs.** What a handle belongs to decides, and the person sees only that it moves.

| The pull | What changes | What stays adjustable |
| --- | --- | --- |
| A face of a solid; the wall or floor of a cut; a corner of a cut in its own plane | A number of that step: size, depth, radius, one point of its outline | Everything |
| An edge of a solid, or a corner in the plane of its face | The solid becomes a drawn outline pulled along. Same solid, flat faces | The outline's points, the length |
| A corner out of every plane, or edges that don't run the same way | The solid becomes a cage. One line says so: "This box is now a free shape. Its size is under Dimensions." | Points, edges, faces. Undo takes both back, and *Back to a Box* does it later |
| With the key for giving held on a whole part or a round one | The space bends, smoothly or by a wheel-set reach; it ends at the surface | Everything below, seen through the bend |

The owner agreed on December 31, 2026 to these six. They were judged from pictures and words, so each is felt again in the first build, and each is one place in the code:

1. A face that is no longer flat **folds**: outward when pulled out, inward when pushed in, and a key turns the fold.
2. **A plain drag on a corner sizes the box,** the far corner held. With the key for giving that corner alone moves.
3. **A pocket cut earlier rides on its face** and keeps its shape.
4. **Bevels keep their width** in millimeters.
5. **A round rim shows no points until one is added,** and the rest of it stays round.
6. **Pulled through itself is allowed.** The crossing is marked red; the hand is never stopped.

- **Handles are found, not stored.** Rays around the pointer, the faces near where they land, then a walk to where two or three of them meet. Tried through the real `Gauge` on 15 made-up parts of 50 cuts with bevels, copies, mirrors and bends (test 3): of 15,359 hovers **none showed a handle that isn't there.** Of corners 1.8% were missed, most of them with a true edge shown instead, and of edges 0.5%. What follows from it:
  - The rays and the questions both go to the recipe with every seam at zero. With rays at the beveled shape 1 to 6% of the corners were missed.
  - The pointer gets a walk of its own that stops at a third of a pixel. `Gauge::hit` goes on to a billionth of the part, and one ray along a face took up to 18 ms.
  - A hover took 0.5 to 2.7 ms in the middle on one slow thread, but 1 in 100 took up to 5.4. So it runs beside the window, and the last answer stays until the new one is there.
  - Many misses are at slivers less than half a pixel thin. A handle that small isn't lit up at all; coming closer shows it.
- **Only the solid that owns the handle becomes a cage,** never the whole object. Cuts before and after stay cuts. So no earlier step can change under a cage; what an earlier cut can lose is its face, and then the rule for red steps holds. When a face folds under a pocket, the pocket goes with the half its middle is on.
- **A solid keeps its names when it changes its kind.** The step keeps its id. The box's six sides (`+x` to `-z`) become the first names of the outline's sides and of the cage's faces, and its corners' names, made of the three sides that meet, those of the points. So every cut, bevel, stroke, measure and pin that hangs on the box hangs on after the first pull. A face that folds stays **one** face with one name; its flat pieces are numbered inside it, and what hangs on it goes with the piece its middle lies on. When a loop cut, or an outline drawn on it, splits a face, the half with the face's first point keeps the name, and the other gets a new one that says where it came from; what lies on that half moves over, because the place says so and it is no guess.
- **Numbers that are gone sleep.** A key, an expression or a wire on the box's width stays at the step, is marked, and does nothing while the solid has no width. *Back to a Box* wakes it. That way back gives the box with the size around what is there now; what hung on faces only the cage had turns red. The line that says "now a free shape" also says when something driven went to sleep.
- **A cage that crosses itself is solid wherever its surface winds around a place, however often and either way around.** Only where it doesn't is air. So no hole opens where parts overlap, and a corner pulled out through the other side stays solid. Picture, cuts, weight, export and stage 5 all ask this one rule. The value is measured to the outside surface; sheets that lie inside the solid may make it smaller, never larger, until piece 7 takes them out. The crossing is marked red because seams near it can come out smaller.
- **From giving to a cage.** A bend folds over itself when a corner goes past the middle of the solid. On one corner, giving makes a cage from the start, so there is no change under the hand. On a whole part it bends, and the bend holds at the place where it would fold, with a mark; *Make It a Cage* goes on from there.
- **A cage's distance is exact,** so cuts and bevels after it are what they say. On the owner's 4090, at 3840 x 2160 with 50 cuts in one part in plain gray, the picture stays within 25 ms of the hand **in the middle up to 768 triangles, about 384 faces of four corners, with sharp edges,** in every view, pulling and turning (`orrastra/point-pulling/00-START-HERE.md`). In 99 of 100 pictures it is 27 there; up to 192 triangles those are within 25 too (24.4 at worst). That was a program of its own, without scene and nodes, for which *The hand* sets 5 ms aside. The table has the middles, from the best view to the worst.

  | Triangles | Everything worked out anew, ms | Only near the hand | Turning the view |
  | --- | --- | --- | --- |
  | 768 | 19 to 25 | 9 to 22 | 17 to 24 |
  | 3,072 | 28 to 37 | 13 to 27 | 23 to 29 |
  | 12,288 | 55 to 75 | 23 to 42 | 41 to 44 |

  Round bevels on every hard edge add 0.4 to 4.2 ms. They were not run at 192 and 768; seen close, 768 with them will most likely miss.
- **Only what is near the hand is worked out anew, from the start.** It helps neither turning nor a pull on a whole side. **There is no limit that stops the hand:** a bigger cage trails a little more. To make bigger ones quicker, in this order and none of it tried: one picture on its way at a time instead of two; one plane for a cell in which only one flat face passes; smaller cells; the card's own ray hardware for the first hit.
- **Extrude, inset and loop cut** are steps on faces while the solid is one of numbers or outlines (an extruded face is a solid joined on, an inset one with a depth is a cut). On a cage they change its points and faces. The same key and the same strip in both cases.
- **No tool is there only to keep a mesh tidy** (the owner, Jan 1 2027). Our solids have no holes to close, no doubled points and no polygons to arrange, so these are out: fill and grid fill, merge points and auto merge, dissolving to clean up, subdivide, poke and triangulate, support loops, and quads and UV seams by hand. Three others have a good aim and get a way of their own, which leaves what is round or smooth as it is:
  - *Bridge* is a true curve from one face to another, a step of its own that changes neither of the two. First between ends with the same outline, circles included, by exact bends in one plane. Ends that differ, or a twist on the way, wait for a solid that goes over from one outline to another.
  - *The knife* belongs to the cutter: an outline drawn on a face, true circles included, splits the face and leaves it flat, and what is inside can be pulled.
  - *Loop cut* stays as it is until *Add a Section* takes its place: a ring that is moved and sized, and the shape flows smoothly through it. *Add a Section* is there (DESIGN.md, *Shapes*), on any part; Loop cut goes once the owner has tried both.
- **Soft shapes** are the same cage with a switch, smoothed, with a crease on each edge, drawn as stage 3's curved sheets. Fields and smooth cages join and cut like any two solids.

### Placing

- **One snap for all tools:** objects, cuts, points, curves, lamps, origins and the 3D cursor ask the same part for "the nearest thing worth snapping to". It answers from the same handles as the hover, so a hole's middle, an edge's middle and a rim's center work on any recipe. The dot is shown before the press. Ctrl turns snapping around for as long as it is held, and Shift makes any drag fine; both together work.
- **One plane for all that is drawn:** the face under the pointer, the view, an axis, or a work plane that stays. It is shown before the press, with its two directions, and a box lines up with the solid that made the face.
- **Origins and the 3D cursor by hand:** grab them, with snapping, or put them on the picked point, edge, face or hole. The numbers have been in the scene since stage 2.
- **Handles for move, turn and size in the view,** with a click on one to type. They are drawn over the picture and never in it.

### Sculpting

- **A sculpt is a step like any other.** It holds strokes, as the first file already keeps them: place, pressure, tilt, turn and time, in the shape's own space. The recipe below stays a recipe.
- **A tile holds one of two things.** Where the shape below is smooth, the *difference* to it: small numbers, and the recipe stays exact below them. Where a crease of the recipe's value passes through the tile, the *whole distance*. Such a crease runs on from every edge into the solid, and from every inner corner into the air, so it meets the new surface wherever a brush takes an edge off or lays clay over it. A difference in cells can't take it out: both reviews measured a line along the old edge where the facing is 30 to 130 degrees off, at every cell size, against 0.4 to 11 with whole distances. The two meet by a weight that runs from one to the other across a tile, so at the end of a stroke the smoothed edge turns back into the sharp one. Where nobody sculpted there is no tile, and edges are exact.
- A 2026 paper keeps its edits as a difference too (*Looked at*); only its summary could be read, so this rests on test 4 and not on the paper.
- **Counted:** a tile is 512 numbers of 2 bytes, 1 KB, with its own scale. A rock of 2 m has some 24 square meters; at cells of 1 mm that is about 1 million tiles, 1 GB; at 0.5 mm 4 GB. So sculpts come under the one limit for the card's memory, are loaded by what is seen like other big things (stage 3's piece 10), and lie packed in main memory and on the disk. Piece 18 adds their line to stage 3's table of the card's memory.
- **Tiles have sizes.** The brush chooses how fine: a cell is a small part of its radius, and only where it touches. The old app had one cell size for a whole object (its longest side divided by 256), which made small detail on a big part impossible.
- **The hand never waits.** Dabs are worked out on the processor and not, as first planned, on the card: a cell is a part of the brush, so a dab costs the same however big the brush is. Measured Dec 31 on 4 cores: 260 to 480 dabs a second for most brushes, 180 for *Smooth*, 70 to 130 for the four with the finest cells (*Clay Strips*, *Crease*, *Trim*, *Draw Sharp*); a hand lays some 50. So the same stroke leaves the same bits on every PC, a lost card loses nothing, and undo, picking and the file read what is there. The card gets the tiles that changed. If the difference ever grows steeper than the drawing allows, that tile is evened out behind the hand.
- **Undo gives back the changed tiles** and plays nothing again. Within one build strokes are played again when a step below changes, when the detail is raised, or when a stroke in the middle is switched off; the last picture stays meanwhile, and the work can be stopped.
- **The tiles are the kept result, the strokes say how it was made, and both are in the saved file.** Opening a scene plays nothing again, and it is the same shape, bit for bit, on every PC. A later build may play strokes a little otherwise, and more so after many smears. So playing again there is a new result: it happens only when something below changed or the person asked, it is an undo step, and the step's line says so. The same holds for paint that depends on what lies under it (smear, clone, blur); other paint follows from its strokes alone.
- **What goes to the disk, counted.** The journal gets the stroke when the pen is lifted: 48 letters a dab, some 10 KB. A cell is a part of the brush's size, so a stroke touches a few hundred to a few thousand tiles however big it is, 0.3 to 3 MB. Changed tiles are written to the session's folder once a minute, each once however often it was gone over, packed: under 1 GB for an hour of a thousand strokes, where a render writes up to 24. After a crash the strokes since the last such write are played on top, so nothing is lost. Test 4 measures all three numbers.
- **While an older cut is dragged under a sculpt, the sculpt rides along at once:** the new recipe with the old differences is right everywhere but near the moved cut. Tiles with whole distances don't know the recipe; those near the cut are shown as they were, marked by a faint tint, and are played again when the hand lets go. No drag ever waits for that.
- **When the recipe below changes,** strokes go with the face they are on, as paint does. One whose face is gone stays in the list, marked.
- **Sculpt layers** are such steps with a strength.

### Paint and materials

- **Paint is strokes too, on a face, in the solid's own axes.** So it needs no UVs, survives a cut and a changed size, and can be worked out finer later. A layer is a node: strokes, a fill, a picture, or a rule such as edge wear.
- **Strokes are worked out into stage 3's swatches,** by the ones near each patch. Where hundreds lie over each other the oldest are gathered in tiles of color beside the surface; that is a store that can be made again, never the truth.
- **A stroke knows which side it was painted on,** so paint on one side of a thin wall never shows on the other.
- **A layer has two numbers, how much it covers and how thick it is,** and the panel never mixes them up. What a cut, a scratch or a worn edge shows is worked out from the order of the layers and their thickness (stage 3 draws it, piece 17). A thick layer becomes shape. The plan asks that the change can't be seen, and that this is tried early: test 5.
- **One list of layers** for paint, rules and smart materials, on top of the object's one material and finish. A smart material stays linked or becomes the object's own, and says which.
- **Brushes are things** with a name, a picture, settings and a place in the library. Size, pressure, spacing, falloff, tip, steadying, symmetry and what a brush may touch are one part, shared by sculpting, painting and, in stage 5, hair.
- **Eight brushes stand in sight** for sculpting and eight for painting; the person pins others. All are in the ring's search.

### Library, import, export

- **One library** for parts, cutters, brushes, materials, lights and whole pieces of scenes. A thing in it is a small scene of ours in a folder, so everything that can be saved can be shared. Putting it in the scene copies it or links it, by choice, and a linked one can have changes on top.
- **One import that looks at the file.** Dropping a file asks nothing that it can find out; size, axes and what was left out are said afterwards, and can be changed after the import. Everything that comes in keeps where from, so a newer version can take its place with materials and paint kept.
- **What is brought in stays what it is.** A mesh is a mesh and can be cut; it becomes a field when somebody asks.
- **Export and UVs come after the launch** (the owner, January 1, 2027): pieces 26 and 27 and test 7. The next two points say how, for then.
- **An export is made from the recipe,** with sharp edges in it, by a size of error in millimeters and not by a resolution. It is written whole and then swapped in.
- **UVs are made at export,** without being asked for. Nobody has to mark a seam or pack by hand, and imported UVs are never touched.

### "For real"

The plan has two kinds of touch: *Shape it*, clay without marks, and *For real*, where metal dents and wood splinters because of what it is. The second needs the solvers for breaking and bending, which are stage 5. So this stage makes claw, sword, mace, fist and branch as brushes that only shape, along a line drawn by hand, each stroke a step; and stage 5 gives the same brushes the material's answer. The owner agreed (December 31, 2026); it moves their car door to stage 5.

### Describe it

The owner's own words: ideas come out by describing them, and words and yes-or-no reactions must work as well as hands. Typing what one wants stays an option beside the hands, for shaping as for clothes, and never the only way (the plan's rule that everything can be done by hand).

- Words go to the AI program the person connected in stage 2, with what is picked, by name, and a picture of the view. It answers with ordinary steps through the same commands. Nothing can be made this way that has no control on screen.
- What it makes is a **suggestion** first: steps drawn in the view but not yet in the scene, one to four of them side by side. The person says yes, no, or more like this one, by a click, a key or a word. A yes is one undo step, and every number in it can be changed.
- With AI off the same row of variants exists for the numbers of a step: a person spreads one or two settings, looks, and picks.

This is piece 35.

### What the scene must say from the start

What no later step can add, so it goes in with the piece that first needs it:

- a cage: points as `[x, y, z, "id"]`; faces as lists of point ids, with an id of their own; for an edge, by its two points, a bevel's size and a crease; the solid it was made from, with its numbers
- the flat pieces of a face that folds, as lists of its point ids, because a face of five points can be cut in several ways
- which old names the first faces and points of a changed solid stand for, both ways; its sleeping numbers with their keys, expressions and wires
- that inside is where the surface winds around at least once
- of a seam: whether it goes by the edge or by nearness
- a sculpt's tiles, as data beside the scene, each with what it holds (difference or whole), its weight, scale and cell size; with the key of the shape they were made on
- on what a cut hangs, and whether it stays put; *through* and *up to* as words with the face they mean
- a bevel's edges by name, its size as typed, and what the number measures
- a stroke: the brush as it was then, in full, not a link to it; the version of the brush's code; the detail it was made at; the face it began on; which mirror or ring made its copies
- a layer's coverage and thickness as two numbers; whether a smart material is linked
- a work plane, a measure, a note and a reference picture as things with an id
- for all that came from a file or the library: which, which version, which of its things, and the options

A tool that needs something of this kind changes this list first.

## Tests first

Piece 0. Throwaway programs in the shared files, never here, on made-up shapes. Tests 1a, 2 and 3 begin on a processor in the cloud; the others need the owner's PC, with leave, one at a time, with stage 3's limits against a hang (STAGE3.md, *Tests first*).

| | Question | Passes | If it fails | Decides |
| --- | --- | --- | --- | --- |
| 1a | **Now, in today's window:** command, scene and nodes up to the new recipe, for a cut dragged in a part of 50 and of 500 steps, that part alone, in the hall and in the town | 5 ms, 99 times of 100 | the tool hands the step's numbers to the view directly, the scene follows. **Done, see below** | 1 |
| 1b | The whole way to the picture in the real app, at 3840 x 2160 in *Solid*, with stage 3's view: the same drags, also close up on crowded cuts, with the time of each part (scene, journal, nodes, cells made ready on the card, picture); hover and snapping among everything in the hall and the town | the changed shape is on the picture within 25 ms, 99 times of 100, in the drag and after letting go; a hover or a snap under 4 ms on a worker | as said in *The hand*, by which share was missed | 1, 2, 3 |
| 2 | Seams that belong to an edge: edges that end, squarely, leaning out and leaning in; two and three beveled cuts beside each other, in every order; three and more faces at a corner, round against flat at every angle; copies; 50 cuts crowded together. Shapes with one value; something joined on beside a gap; places in the air. Then on the card, worked out at each place and along each edge, at rest and in a drag | walls stand and gaps stay open; a wall with a leaning far side keeps its height within 0.1 mm; a round that runs out through a face keeps its size to the end within 0.001 mm; what the old rule got right is the same; the value is nowhere above the true distance; the cutting test's hardest case still within the view's 18 ms, or no slower than it is today | a wall is only promised where there is one cut beside it, and the strip warns. **On a processor done, see below; the card is open** | 4 |
| 3 | Handles through the real `Gauge`: with bevels, copies, mirrors and bends, in a part of 50 cuts | no handle that is not there; under 1 in 100 missed; a hover under 2 ms on one thread | the last answer stays while a slow one is worked out; fewer rays. **First half done, see below** | 1 |
| 4 | Sculpting on the card: a 5 mm brush on a 2 m part made of a recipe, 200 dabs a second, until 1 million tiles are there; **smoothing, flattening and clay over a sharp edge, a cut and a bevel;** one grab that moves the surface 100 mm; then undo, and a cut below dragged | the picture within 25 ms of the pen; an undo within one picture; sharp edges beside the stroke untouched, and no line where it went over one (facing within 1 degree of a 20 mm round at cells of 0.5 mm); 1 KB a tile, the grab's too; the numbers for the disk as counted | whole distances in every tile that is touched; a bigger smallest cell, said on screen | 18 |
| 5 | A thick layer: mud from 0.1 to 20 mm, painted slowly, on a flat face and over an edge; where it changes from thickness to shape | the owner can't point at the change in blind pairs, still and moving | thickness is shape from the start, for layers that can get thick | 22 |
| 6 | 10,000 strokes on one object, 300 over the same spot: painting on, turning the view | a new dab within 25 ms; no swatch waits over 50 ms | gather in tiles sooner | 17, 20 |
| 7 | **After launch.** Export: sharp edges, UVs and quads by the free programs named in *Looked at*, against the old app's own, on 20 made-up parts | sharp edges kept on all; fewer pieces and less stretch than the old app's | the old app's way is written anew | 26, 27 |

**What they said so far** (December 31, 2026; programs and numbers in the shared files under `orrastra/modeling/` and `orrastra/point-pulling/`):

- **1a: 50 steps pass alone and in the town and just miss in the hall; 500 miss, unless one of the last cuts moves.** On a slow cloud machine, not a PC, ms from the command, middle / 99 of 100 under. *Shape* is when the nodes are done, *view* when the 3D view has its parts.

  | Steps, cut that moves | Alone: shape | view | Hall: shape | view |
  | --- | --- | --- | --- | --- |
  | 50, first | 2.0 / 2.7 | 2.1 / 2.8 | 2.7 / 5.5 | 6.6 / 9.8 |
  | 50, middle | 1.4 / 2.4 | 1.5 / 2.5 | 4.0 / 6.3 | 8.4 / 12.1 |
  | 500, first | 16.7 / 64.6 | 16.9 / 32.4 | 18.3 / 66.7 | 24.1 / 38.4 |
  | 500, last | 0.4 / 1.1 | 0.4 / 1.2 | 2.2 / 3.7 | 6.2 / 7.6 |

  The town costs no more than the part alone. Causes and cures are in *The hand*. Two things for 1b: the card draws at most 128 steps until piece 3 of stage 3 is in, so 500 can't be judged before; and the window passes scene and results on once a picture, a wait that comes on top and was left out here.
- **2, on a processor: the rule holds, how it is stored is open.** Numbers and what is left in *Seams*. Three lines of the test are not met as written: flat bevels in pockets shallower than they are, rays at full steps, and 10 walls in crowds. Its first run on the card is in *Seams* too; all cases at 3840 x 2160 are still running.
- **3, first half: nothing false; two limits missed a little.** Corners 1.8% missed instead of under 1%, and 1 hover in 100 up to 5.4 ms instead of 2. *Pulling* says what is done about both, and piece 1 runs it again with that. If corners are then still over 1%, the picture on the card gives the first hits. Drawn outlines, solids with bevels of their own, twist and taper, and the half on the card are not tried.
- **A cage on the card,** in a thread of its own: 25 ms in the middle up to 768 triangles, in 99 of 100 up to 192, without scene and nodes (*Pulling*). One fault stays unexplained: the first version of that program held the owner's other card, a 4080, for 2.8 s on a small picture. So stage 3's limits hold for every program of this stage as well: every loop on the card has an end, a list's length read from its memory is never trusted, work grows only to a cap, and a test stops at the first picture over 0.5 s.

1b needs piece 4 of stage 3 and comes with piece 1. Its result and those of the later tests are written in here with the same reviews.

## Feel, and who judges it

Numbers say that it keeps up. Whether it feels right only the owner can say, and only in the program. So the first build that holds the cube and the panel has a page with six short tries (one minute each) and a yes or no for each: pull a face; pull a corner, both ways; cut and change the depth; move an old cut; bevel an edge; put an origin on a corner. What gets a no is changed before the rest is built on it.

**The race of the panel** is run against a published recording of a similar panel made in Blender with BoxCutter and MESHmachine (the owner's choice, December 31, 2026). The recording is chosen **before** our panel is built, uncut or with its real working time known, and its shapes, cuts and bevels are counted and written down. Then the same panel is made in Orrastra by hand, with the clock running and the file kept. It is a weaker comparison than two people side by side: the other hand, PC and purpose are not ours, and the result says so. "Clearly faster" is read as: at most three quarters of the time. "Edges as clean" is judged from pictures: ours under light like the recording's, beside stills of it. They stay in the shared files.

## Checklists

**Small things are part of done,** as in stages 2 and 3. Every piece names its lines; its pull request goes through them one by one: *works*, *not needed because*, or *comes with piece or stage X*. A reviewer tries five at random, and an empty answer blocks. Where a list and this file disagree, this file is asked first, and the answer goes into both.

The lists are in the shared files, `orrastra/tool-details/` and, for L, `orrastra/picture-engine/`. A range means the lines in it that are marked stage 4. As the lists stood on December 31, 2026, all 809 are here once, and all 207 entries of the old app for this stage in `tests/old-app/coming.tsv` have a piece; `orrastra/modeling/stage4-lines.py` checks both and prints this table.

| List | Its lines go to |
| --- | --- |
| 01 Objects (91) | O-040, O-047, O-112 to 1; O-017, O-018, O-020 to O-038, O-051, O-063 to O-074, O-127, O-130 to O-133, O-138 to 2; O-076 to 3; O-003 to O-016, O-019, O-041, O-044, O-061, O-062, O-075, O-077, O-082 to O-088, O-090 to O-109, O-119, O-122, O-128, O-134 to O-137 to 8; O-089 to 10; O-113 to O-116 to 16; O-079, O-118, O-125, O-126 to 32 |
| 02 Selecting, undo, numbers (28) | S-052, S-065 to S-069, S-116 to S-119, S-137 to S-143 to 1; S-145 to 2; S-078, S-103, S-148 to 6; S-016 to S-042 to 9; S-124 to 17; S-055 to 19; S-120 to 24 |
| 03 Files, list, library (54) | F-064 to F-080 to 8; F-094 to 15; F-159, F-162, F-166 to 21; F-003 to F-055, F-100 to F-107, F-110 to F-118, F-163 to F-165 to 24; F-109, F-119 to F-128 to 25; F-131 to F-138, F-160 to 26 |
| 04 View, nodes (19) | V-193 to 1; V-024 to 2; V-038, V-168, V-189, V-195, V-200 to 6; V-181 to 9; V-062, V-072, V-073, V-197 to 16; V-066 to V-071, V-074, V-199 to 32 |
| 05 Cutting (212) | C-168, C-193 to 1; C-013 to C-017, C-020, C-021, C-033 to C-036, C-039, C-040 to 2; C-001 to C-012, C-018, C-019, C-022 to C-032, C-037, C-038, C-041 to C-060, C-064 to C-078, C-080 to C-085, C-199, C-200, C-210, C-214, C-218 to 3; C-108 to C-136, C-179 to C-181 to 4; C-161 to C-167, C-213, C-219 to 5; C-089 to C-107, C-182, C-183, C-195 to C-197, C-217 to 6; C-061 to C-063, C-139 to C-147, C-209, C-212 to 10; C-079, C-086, C-087, C-148 to C-157, C-211, C-215, C-216 to 11; C-169 to C-178, C-201 to C-208 to 13; C-158 to C-160 to 14; C-088 to 15; C-185, C-220 to 16; C-189 to 20; C-187, C-188 to 22; C-186 to 23; C-198 to 26 |
| 06 Points, faces, curves (138) | M-001 to M-003, M-007 to M-011, M-027, M-029 to M-031, M-033 to M-037, M-123 to 1; M-032, M-038 to 2; M-051, M-075 to 4; M-028, M-040, M-043, M-046, M-047, M-052, M-057, M-060, M-065, M-066, M-068, M-071 to M-073, M-080, M-082, M-137 to 5; M-004, M-097 to M-105, M-136 to 6; M-005, M-006, M-041, M-042, M-044, M-048 to M-050, M-053, M-059, M-062, M-067, M-070, M-074, and of M-061 connecting two points, to 7; M-069, M-076, M-106, M-107 to 34; M-012 to M-026, M-039, M-081, M-124 to 9; M-064 to 10; M-083 to M-094, M-096, M-125 to M-128, M-138 to 12; M-063 to 13; M-095, M-129 to M-131 to 14; M-077 to M-079 to 16; M-119 to 26; M-108 to M-110, M-114, M-115, M-120 to M-122, M-133 to 27; out: M-045, M-054 to M-056, M-058, the rest of M-061, M-111 to M-113, M-116 to M-118, M-132, M-134, M-135 |
| 07 Sculpt, paint, materials (169) | P-001 to P-021, P-023 to P-030, P-032 to P-035, P-071, P-074 to P-079, P-152 to P-158, P-163, P-179 to 17; P-022, P-031, P-036 to P-043, P-061, P-062, P-066 to P-068, P-073, P-080, P-164, P-165, P-167, P-168, P-178 to 18; P-044 to P-060, P-063 to P-065, P-166 to 19; P-082 to P-097, P-112, P-151, P-162 to 20; P-098 to P-110, P-159 to P-161, P-170 to P-172, P-176, P-177 to 21; P-142 to P-148 to 22; P-117 to P-140, P-173 to 23; P-111, P-116 to 25; P-113 to P-115, P-180 to 26; P-169 to 27; P-081 to 32 |
| 08 Light, camera (52) | R-062 to R-092, R-094 to R-106 to 28; R-001 to R-042, R-045, R-061 to 29; R-043, R-044 to 30; R-093 to 31 |
| L Lighting tools (40) | L-001 to L-029 to 29; L-030 to L-049 to 30; L-050 to L-062 to 31 |
| 11 World (4) | W-072 to 8; W-073 to 25; W-134, W-139 to 32 |
| 10 Simulation (2) | T-158, T-203 to stage 5 |

Some of these lines came with stage 2 already or are half there. The piece says so in its answer.

**Two lines leave this stage** for stage 5, where hair is: T-158, the brush for its density, and T-203, saving a hairstyle. **Where the lists' tools disagree,** the lists' own picks are taken; and these two touch the feel most: drawing a cut and then moving sets the depth, with the last depth already shown, and a click keeps it (a setting makes it one motion); Alt draws from the middle, Shift evens the sides, and after the drawing Shift means fine.

**The old app's 207 entries:** the cutter's four commands to 3; the five bevel commands to 4; `field_pick`, `field_pull`, `field_select` to 5; the edit commands, the steps' commands and the node `field_edit` to 6; the cage's and `field_loopcut` to 7; slot, panel line and plug to 11; curves and smooth surfaces to 12; the 18 `parts_*` and the weld seams to 15; `field_measure` to 16; sculpting to 18, its layers to 19; paint layers, `mask_*` and `tex_*` to 20, paint tools to 21; the strength table to 23; library and presets to 24; import to 25; export to 26; UVs, quads and retopology to 27; Camera Match to 31; reference pictures to 32. A command that is merged into a new one keeps its name for scripts.

## The pieces

One pull request each. **One writer for each part of the code**; otherwise as many side by side as the table allows. A file outside one's own part gets only the lines that connect it. New crates: `tools` (what a hand does to a shape: moves and keys in, commands and marks out; knows no window, so a test or a script can be the hand, as in the cutting test), `strokes`, `sculpt`, `paint`, `exchange`, `flat` and `photo`. A piece that finds it doesn't need one leaves it out.

| | Piece | Own part | Needs here | Needs of stage 3 |
| --- | --- | --- | --- | --- |
| 0 | Tests | shared files, not this repo | | 4, 7, 17 for some |
| 1 | Handles, and the frame of a tool | new `tools`; `field/handles`; `core/tools.rs`, `window/dragging.rs`, `window/picking.rs`; the strip and the ring in `window` | 0: 1a, 3 | 3, 4 |
| 2 | Snapping, planes, cursor | `tools/snap`, `tools/plane`, `tools/gizmo` | 1 | |
| 3 | The cutter | `tools/cut` | 1, 2 | 3 |
| 4 | Bevels and seams | the seams in `field` and `field.slang`; `tools/bevel` | 0: 2; 1 | 3 |
| 5 | Pulling points, edges, faces | `tools/pull` | 1, 2 | 3 |
| 6 | The step list | steps in `scene` and `core`; `window/panels/steps.rs` | 1 | 5 for the panels' place |
| 7 | Cages | `field/cage`, `tools/cage` | 5, the 4090's answer | 3 |
| 8 | Origins, copies, order among objects | `core/commands` for objects; `tools/place` | 2 | |
| 9 | Picking many parts | `core` picks, `tools/pick` | 1 | |
| 10 | Patterns and mirrors | `tools/pattern` | 3, 6 | 3 |
| 11 | Lines, slots, holes, hardware | `tools/groove`, `tools/hardware` | 3, 4 | 3 |
| 12 | Curves by hand | `tools/curve` | 2, 9 | 26 |
| 13 | Solids from outlines; hollow; bend | `tools/solid` | 3, 5, 12 | 3, 11 |
| 14 | Text and logos | `nodes/shapes/text`, `tools/text` | 3 | |
| 15 | Parts and welds | `core/parts`, `window/panels/parts.rs` | 6, 8, 11 | 3, 5 |
| 16 | Measure and check | `tools/measure` | 2 | |
| 17 | Brushes and strokes | new `strokes` | 1 | |
| 18 | Sculpting | new `sculpt` | 0: 4; 17 | 3, 7, 10, 11 |
| 19 | Masks, groups, sculpt layers | `sculpt/masks`, `sculpt/layers` | 18 | |
| 20 | Paint layers and rules | new `paint`; `window/panels/layers.rs` | 0: 6; 17 | 6, 7, 17 |
| 21 | Paint tools | `paint/tools` | 20 | |
| 22 | Layers with thickness | `paint/thick` | 0: 5; 20 | 11, 17 |
| 23 | Materials by hand | `window/panels/material.rs` after stage 3; `material/given` (the strength table) | 1 | 5, 6, 17, 25 |
| 24 | Library and links | `core/library`, `scene/links`; `window/panels/library.rs` | | 5 for materials in it |
| 25 | Import | new `exchange` | 24 for paths and versions | 11, 25 |
| 26 | Export, **after launch** | `exchange/out` | 0: 7; 25 | 25 |
| 27 | UVs, quads, retopology, **after launch** | new `flat` | 0: 7; 7 | 11 |
| 28 | Cameras by hand | `tools/camera`; `window/panels/camera.rs` after stage 3 | 2 | 16, 27 |
| 29 | Lamps by hand | `tools/lamp`; `window/panels/light.rs` after stage 3 | 2 | 9 |
| 30 | Rigs and looks | `core/looks` | 24, 29 | 18 |
| 31 | Light from a photo | new `photo` | 28, 29 | 8, 9, 18, 23 |
| 32 | Reference pictures, looking at one thing | `window/overlays.rs` after stage 3 | 2 | 4 |
| 34 | Soft shapes and clay | `field/soft`, `tools/clay` | 7 | 3, 11 |
| 35 | Describe it, and variants | `core/suggest`, `window/panels/variants.rs` | 1, 3, 5, 6 | |
| 33 | The owner's three tries | shared files; `tests` | all it tries | 28 |

Numbers are names, not the order. An empty last column means: nothing of stage 3 beyond what the pieces before it already needed. **Who writes a panel** is the piece that brings the settings, in a file of its own under `window/panels`.

Lists that many pieces add to (commands, node types, `names.txt`, DECISIONS, WORDS, `about.toml`) have one entry a line, sorted.

**Until the library (24) is there,** 3, 11 and 17 keep a person's cutters, kit pieces and brushes as files in their own folder, in the library's form, and 24 takes them over. 26 exports without UVs until 27 is merged, and says so.

**Order.** Three groups, and the first carries the stage.

- **A, the cube and the panel.** 0 first: 1a, 2 on a processor and 3 are done, 1b comes with piece 1. Then **1 alone:** handles, names, the frame of a tool, the strip and the ring are what the others build on, and it gets the core design review before that. Then 2, 4, 6 and 9 side by side; then 3 and 5; then 7, 8, 10, 11 and 16. **When 1 to 11 and 16 are merged there is a build for the owner** with the page of short tries and the panel's race. The offer stands beside the work; nothing waits for it.
- **B, surfaces.** 17 as soon as 1 is in; then 18 and 20 side by side; 23 when stage 3's materials are there; then 19, 21 and 22. The painted window is tried when 22 is in.
- **C, around it.** 24, 28, 29 and 32 as soon as what they need of stage 3 is merged; then 12, 13, 14, 15, 25 and 30; then 31, 34 and 35. 26 and 27 wait until after the launch, and no piece needs them. They share no code with A and B beyond `tools/snap`.

33 comes last and holds nothing of its own back.

**Reviews.** Every piece: a fresh Opus session. A second review by Fable for all that touch the card, threads or saved files: 1, 3 to 7, 10, 13, 17 to 22, 24, 25, 31 and 34, later 26, and the parts of others that change a scene's file.

**Tests.** All checks on GitHub stay under 15 minutes together. What a tool does is tested through `tools` with made-up hands: moves in, scene out, no window. Every new drag is in `every_tool_gives_back_what_was_there`. Chance parts (steps, pulls, cuts, reorders, undos) run through thousands of cases for three rules: undo gives back the same file, nothing is attached by a guess, no ray goes through. The rows of M-004 (which edits survive which change) are one test each. Feel and speed are measured on a real card by hand, with leave.

**Test scenes,** made by code: a cube; a bracket with a pocket, a hole, a boss and a notch; the panel of 50 cuts; a part of 500 steps; a wall between two cuts from 8 to 0.1 mm; a soft grip; a rock to sculpt; the painted window; a rack of small parts as a library.

### What changes in the foundation

| Today | With stage 4 | Piece |
| --- | --- | --- |
| A pick is objects or nodes | It can hold parts of a shape, by name | 1 |
| The third clock ends with the first picture after an input | It ends with the picture that shows the change | 1 |
| A tool of the view sends a command for objects | Tools of shapes live in `tools` and send commands through the same rule | 1 |
| A box in the view takes what is behind too | A switch, front only or through | 9 |
| A seam acts wherever two surfaces are near | Where they meet, and held back where a wall is too thin. Acting by nearness stays as a choice for soft joins, and is what `Smooth` always does. A step of a scene saved before keeps it, so the scene looks as it did, and its strip offers the new way | 4 |
| `crates/cutting`, a program of its own | Gone; its cases are `orrastra --trial --cuts` | 3 |
| Every node of a chain is a job of its own; old results are cleared all at once; the view goes through all objects twice a move | A thread goes on with the node it made ready; cleared in small portions or at rest; unchanged objects keep their parts | before 1b |
| A scene holds the assets it uses | They can also be files of the library, linked or copied | 24 |

### What stage 3's engine has to hold for it

Stage 3 draws every kind of shape by a row in its table (STAGE3.md, *Which shape is drawn how*), and its piece 3 fails a test when one has none. These are the rows of stage 4. A row goes into that table, with the code, by the piece here that brings the kind; the piece of stage 3 it reopens is named, and its writer or a second review by Fable looks at the change.

| Kind | On the card | Reopens | Brought by |
| --- | --- | --- | --- |
| A cage with flat faces | the exact distance to its faces, sorted into the same cells; inside by winding; only the cells near the hand made anew in a drag. Within 25 ms in the middle up to 768 triangles, no limit beyond | 3 | 7 |
| A soft cage | curved sheets that agree at their borders; distances in cells where something cuts it | 11 | 34 |
| A sculpt | a new step in the recipe's list: *add what the tile says*, or *take the tile instead*, by the tile's weight. Each tile has a bound on how fast its value grows, so rays shorten their steps there; the facing comes from the sum; a tile's version goes into the key of the swatches on it. Not curved sheets, which stay for what has no recipe | 3, 7, 11 | 18 |
| A seam that goes by the edge | no formula of two distances: a size read from a table along each edge, made on the processor when a step changes, in a drag for the edges it touches. Solids give out their faces near a place. Shorter ray steps near a seam | 3 | 4 |
| The bend of giving | the row `Deform` with a lattice: steps shortened by its real stretch, ends at the surface | 3 | 34 |
| Layers that got thick | *add what the tile says*, with the layer's material | 17 | 22 |

Because the third and fourth change what piece 3 reads for every step, piece 3 is asked to leave room for them now: a step may give out more than one face, and may read a table or tiles. That is one line in STAGE3.md, in this pull request.

### 0. Tests

*Passes if* every row of *Tests first* has its answer in the shared files, with the program, the PC and the numbers, and this file says what follows.

### 1. Handles, and the frame of a tool

*A person can* move the pointer over any solid and see its points, edges and faces light up, pick them, see what each belongs to, and find the same frame around every tool: the strip, the ring, typed numbers, *Adjust Last Operation*.

Handles by asking the recipe, seams at zero under a bevel, on every copy and mirror; what is round says so and shows no points. References as in the first file, with the rule for what is gone. The strip and the ring as parts that any tool fills. Keys in a tool, shown where the person is; temporary keys; the last operation, again or changed, also after another tool. The third clock.

A second way for the drag: the tool hands the numbers of the step it holds to the view, and the scene follows; both give the same picture.

**Built:** all but test 1b, which needs piece 4 of stage 3 and a real card. How it works: DESIGN.md, *Picking and tools* and *Measuring the window*.

*Passes if* tests 1 and 3 hold in the app; on thousands of chance parts what lights up, what a click takes and what the panel names are the same; a pick survives undo, saving and opening; one side of a plate is pulled, and what hangs on its other faces stays where it was; a tool made only of its command and its numbers has strip, typing, cancel and undo without a line of its own; everything can also be done with keys alone.

#### Its joints

What pieces 2 to 16 build on, as words and types. A type here is a promise about what goes in and out, not the last word on its fields. What is written into scenes (*Names*, *Anchors*) can't be changed cheaply later, so it matters most.

**Names.** A *handle* is a face, an edge or a point of a solid, said by the parts of solids that make it. A part is named as faces are since stage 2 (`field::Face`): the node that made the solid, which of its solids, which side, which copy.

```rust
/// field. One part of one solid, for good.
pub struct Face {
    pub by: Arc<str>,                    // the node
    pub solid: u32,                      // which of its solids
    pub side: String,                    // `+x`, `wall`, `s` and a side of an outline; new: `p` and a point of it
    pub copies: Vec<(Arc<str>, Which)>,  // was one number. The steps that copied it, from the solid outward, and which copy
}
pub enum Which { Copy(i64), Every }      // more kinds below, in *The way it came*
pub enum HandleKind { Point, Edge, Face }
pub struct Handle { pub kind: HandleKind, pub of: Vec<Face> }  // sorted by name
```

- **A face** is one part, **an edge** two that meet there, **a point** three.
- **A name is read as "where these parts meet",** whoever else meets there too. So a later cut through a corner, or another order of the steps, changes nothing for a name that is written. Where more than three meet, a new name takes the first that pin the point down, by their names, never by their place among the steps, and never two in one plane; the same for an edge.
  **Two handles are the same when they are of one kind and stand at the same place,** not when their lists are equal: that is what a click on a picked point, and the list of picks, go by.
- **The upright edge of a drawn outline is the outline's point,** `p` and its id, not the two sides beside it. With a point put in next to it, the pair of sides would be another pair, and a bevel there would turn red for nothing. So its corners are two parts: `+z` and `pb`. For this an outline keeps two names for each point: its own, and that of the side after it.
  A scene of stage 2 can hold such an edge as `{sa, sb}`: that is read as the point between them.
- **The first names stay when a solid changes its kind.** An outline made from a box calls its sides `+x` to `-y` and its points `+x+y` and so on, and reads `{+x, +y}` as that point. A cage does the same for its faces and points; its own new ones have `f` and `p` with an id, and an edge of it is its two points.
- **What came from which is kept by the solid.** *No later edit rewrites an anchor.* When a pull splits a face, or a point is put into a side of an outline, the solid writes beside the new side the name of the one it came from (`"from": "sa"`, on the point where the new side starts). A name then means that side and all that came from it: what hangs on all of a face hangs on both halves, and what hangs on a place finds the half its `rest` lies on.
  So nothing has to be looked for in other objects, sessions or add-ons, and undo has nothing to put back.
- **A solid keeps its own axes when it is pulled.** They stand where `center` and `rotation` say, and a pull of a side changes the size and one more input, `off`: where the solid's middle lies from its axes, nothing at first. So a pocket at 30 mm from the middle of a plate stays where it is when the plate's end is pulled out. Moving the solid changes `center`, and takes all that hangs on it along. An outline and a cage have places in their own axes and need no `off`. Piece 5 brings the input, and shows the axes and the box's middle (`center` and `off` together), because turning goes about the axes then; `rest` of today's solids stays right, because their `off` is nothing.
- **Sides that go by a number need an id first.** The points of a turned shape have none yet, so one point more shifts the names of its sides. Until they do, no anchor is written on one, and the panel says why. The flat sides of a many-sided bar go by their number for good: six sides or eight, side 2 is side 2.
- **The inside of a wall** is the side's name with `, inside`, as `Face` says it. The old bevels' `"inside": true` is read as that. Their `"offset"` is a setting of that bevel, not a part of the name.
- **What a mesh, a sculpt or a filter made has no handles,** and the panel says so. A smooth patch is one face without edges; a `Smooth` join has no edge; round is said as *round*, with its radius where there is one.
- **Inside an asset** a node goes by its id there, from outside by `node/inner`, as everywhere since stage 2. Opening one in the editor keeps `node/inner`, and *Save Asset* changes neither. Making an asset of nodes that others hang on gives them longer ids: the command changes the anchors of this scene in the same step, as it does with expressions. So does taking an asset apart, the other way around. The pick and *Previous Selection* are changed with them. What the command can't reach, another file that links this one or parts we can't read, gets `Gone` with the old id in its words. That is a new name for the same thing, not a guess, and the only time an anchor is written anew.

**The way it came.** A solid can come into the finished shape more than once, and the name has to say which one is meant. `copies` is a list of the steps where there is a choice, from the solid outward, each with what was chosen there. It is not a sum: a sum can't say "copy 3 of *Row*". What the choice is depends on the step:

| Step | Written | Without an entry |
| --- | --- | --- |
| A row, a ring, a mirror | the number of the copy | the first. What hung on a solid before it was repeated still hangs on the first |
| Copies on points | the id of the point (`points.ids`), never its place in the list. A join of points mixes its input's number into the ids, so they stay apart. *A known limit:* a wire put in before an old one changes them, and what hung there is `Gone` | all of them |
| A zone | *Repeat*: the number of the run. *For Each*: the id of the point it runs for; of faces and loose parts, the number | all of them. `solid` counts within one run |
| A join that a solid enters by several wires | the id of a node on that way: when the anchor is written, the one next to the join. Read as "the way that goes through this node", wherever on it the node stands | all of them |

- **`"every"` in place of a number means every copy there is,** also those that come when the count goes up. It is for what comes after the row: the rims of a row of holes are there only once the row is cut. Picking a rim gives that one; *All Copies* in the strip, on for bevels, writes `"every"`.
- **Before the row or after it.** What stands before the row is on the solid, so on all copies.
- **A shape that is wired in twice** is one solid in two places. Both light up, and a pull on one moves both. The hand that picks one writes the entry of the join, so a drawn cut, a pin or a measure can hang on that one. Something written before there were two wires has no entry: it is on both, and what needs one place says `Several`.
- In `field` now: rows, rings, mirrors, copies on points, `Every`. Zones and joins need the shape to say who entered where; that comes before the first tool that writes a place.

**Anchors.** What a pick, a step or a pin writes down to say *there*. One form for all, in the scene's file:

```rust
/// nodes. `{"object": "…", "kind": "edge", "of": [{"shape": "plate", "face": "+z"}, {"shape": "cut", "face": "+x", "solid": 1, "copies": [["row", 3]]}],
///          "on": 1, "rest": [u, v, w], "at": [x, y, z]}`
pub struct Anchor {
    pub object: Option<Name>,  // none inside the object's own steps
    pub handle: Handle,
    pub on: usize,             // the part whose solid `rest` is measured in
    pub rest: V3,              // in the own axes of that solid
    pub at: V3,                // in the shape's space, when it was written: only to show where it was
}
```

- `shape` and `face` are the words the old bevels use already. `solid` 0, `on` 0 and no `copies` are left out.
- **`on` is the solid that made the edge or the point: of its parts the one whose solid came last.** It is chosen when the anchor is written and never again. So a pin on the edge of a slot goes along with the slot, and stays when the plate is moved under it.
- **What hangs on a face, an edge or a point hangs on all that has that name:** a cut that splits a face leaves one name, and a bevel on a split edge stays on both halves. **What hangs on a place** (a drawn cut, a pin, a measure) goes by `rest`, so it is in one spot.
- **How `rest` finds the spot.** Take `rest` to where its solid is now, and from there the shortest way onto the sides of the name, taken without their ends. That is the spot, and it is asked for whether it shows. So a place whose face was made shorter, or whose edge now leans another way, moves no farther than it has to; when it lies past the end of its face the answer is `Covered`, and the step goes on there, as the steps say.
  Where the name fits more than once, one spot has to be at least twice as near to `rest` as the next; else it is `Several`. *The limit of that:* `rest` goes along with its own solid, so only a move of the others against it counts: the anchor takes the piece that is at that place now. If they moved by more than two thirds of the way to the next spot, the wrong one wins. With an entry in `copies` that doesn't happen, so tools always write it.
- **Four answers.** Every reader gets them from one function:

```rust
/// field
pub enum Standing {
    Here(Box<Reached>),      // it shows, and here
    Covered(V3),             // its sides are there, but at this place it was cut away or something was put on
    Several(Vec<Reached>),   // the name fits more than once and none is clearly the nearest
    Gone(Gone),              // which node, side or copy is not there, or that they no longer meet
}
```

  `Gone` and, for what needs one place, `Several` turn a step red where `at` was, with *Attach Again*. `Covered` does not: a pocket on a face that a later cut took goes on.
- **A step that is switched off is not gone.** `nodes` sees the switch and says so (`Asleep`, with the step's name). What hangs on it sleeps too, gray, without *Attach Again*: switched on again, all is as it was.
- **What a step hangs on is asked of its solid, not of the shape:** the node that made it and the steps that moved it. So 500 cuts that hang on faces don't look through 500 steps each.
- **A node that makes many solids numbers them in an order that lasts,** or gives them names of their own. Text does neither yet: a letter more shifts the rest. That is piece 14's.

**Finding.** In `field/handles`, for any shape. It is built (`crates/field/src/handles.rs`):

```rust
pub struct Twin { .. }         // the shape with every seam and bevel at 0, and the shape itself. Made once for each shape, in a job
pub struct Eye { from, right, up, ahead, flat }  // where a person looks from, in the shape's own space and in pixels
pub struct Reached {
    pub handle: Handle,
    pub at: V3,                // on the sharp shape
    pub on: usize, pub rest: V3,
    pub out: Vec<V3>,          // which way each side faces
    pub axes: [V3; 3],         // the solid's own, as they lie here: through copies, mirrors and bends
    pub radius: Option<f64>,
}
impl Twin {
    pub fn under(&self, eye: &Eye, at: [f64; 2], reach: f64, kinds: Kinds) -> Vec<Reached>;  // the likeliest first: points, edges, the face
    pub fn stands(&self, handle: &Handle, on: usize, rest: V3) -> Standing;
    pub fn line(&self, edge: &Reached, fine: f64) -> Vec<V3>;  // the edge from end to end, or once round, to be drawn
}
```

- **How.** From where the rays round the pointer meet the sharp shape it goes down the recipe to the solids near there, takes each of their sides as if it had no end, and works out where three or two of them meet. That counts only if there is surface on each of them right beside it. So the places are exact, and nothing is asked in the dark as in test 3's program.
  Beside a round edge more is seen than past the sharp one, so what hides a handle is asked of the shape as it is drawn.
- **One list** for hover, click and drag, as in stage 2: a click takes the first, the next click on the same spot the second.
- It runs in a job, on the shape of the object that the pointer or a pixel within reach of it meets. The last answer stays until the new one is there; a press waits for the answer to *its* place, as clicks do today.
- **A limit.** Where more than 14 sides come near the pointer, as in the middle of a wheel, those in one plane count once and only the nearest 14 are tried with each other, and after 12,000 questions a look stops. Then points and edges can be missing there, the face never. 64 bars round one middle: 8 ms instead of 1,100 to 2,800.
- **What an offset or a shell makes round** is no side. An edge ends where the round begins, and a face that was picked on the round stays there.
- Seams at 0 means: sharp, round, chamfer, columns, stairs and pipe; the bevels of a solid's own edges; bevels on edges picked by hand. Not `Smooth`, not a shell or an offset (their round corners are the shape), not what engraves a line.

**A pick.** `State` gets `parts: Arc<[Anchor]>`, the last one active, beside the objects.

- Parts are only ever of picked objects: picking a part picks its object, and an object that is left out takes its parts along. A plain pick of objects leaves no parts.
- As with objects, no undo step, but part of *Previous Selection*, the journal, a session's copies and the scene's file (an older build ignores it).
- **The list is how `State` holds it, not a promise for the file.** Piece 9 can pick thousands at once, and gets a shorter form for the file (the journal names them only when they are others): a rule like *all edges of this face* with what is left out.
- A part whose place is gone stays picked, grayed, and counts as gone in the panel; tools say so. Undo brings it back, because the name never left.
- `select_parts(parts, how)` is the command, for the hand, scripts and AI alike, and `get_parts()` says what is picked. The same name is the same part, so a click on the other half of a split edge lets go of both. With the first tool that works on parts, a setting can be of the new kind *parts*: a command that has one takes what is picked, or what a script names.

**A tool is data around a command.** The crate `tools` (`crates/tools`) stands on `core`; it knows no view, no toolkit and no card. Moving, turning and sizing objects (`core/tools.rs`) go over to it when `window` is free, and `Look::tool` becomes the tool's id. The frame is built, no tool uses it yet:

```rust
/// tools
pub struct Tool {
    pub command: &'static Command,          // its name, help, icon, settings, and why it can't be used now are the command's
    pub numbers: Vec<Number>,               // which inputs the hand moves, in order: a click goes on to the next
    pub keys: Vec<(&'static str, &'static str)>,  // keys that turn a setting on while it runs
    pub keeps: Vec<&'static str>,           // inputs remembered for the next time. Never a length the hand gave, a mirror or a pattern
}
pub struct Number { pub input: &'static str, pub follows: Follows, pub from: f64 }
pub enum Follows { Out, Along(usize), Across, Around, Away, Wheel }  // out of the held face; along an axis; in the plane; an angle; a distance; a count
pub struct Hold { pub given: Map, pub middle: V3, pub axes: Turn }   // what the hand took hold of
pub struct Drag { .. }                      // one use of a tool, from first to last
pub enum Input { Pointer(Pointer), Next, Wheel(f64), Axis(usize), Typed(usize, Option<f64>), Set(Name, Value), Nudge([f64; 2]), Back, Keep, GiveUp }
pub struct Told { pub ask: Option<Ask>, pub end: Option<End>, pub refused: Option<String> }
impl Drag {
    pub fn new(tool: Arc<Tool>, hold: Hold, kept: &Map, number: u64, camera: &Camera, from: Pointer) -> Drag;
    pub fn take(&mut self, input: Input, camera: &Camera) -> Told;
    pub fn key(&self, key: &str) -> Option<Input>;
    pub fn guides(&self) -> Vec<Guide>;     // lines and a number: what is drawn over the view, in the world
    pub fn strip(&self) -> Strip;
}
```

Still to come, each with the first that uses it: what a tool takes hold of (objects, parts of some kinds, a place on a face), `Way` for the cutter and pulling, and the words at the bottom by the person's own keys.

- **A new tool is a `Tool` with a command and its numbers,** and has the rest: strip, typing, locks, steps, fine, arrows, cancel, one undo step, the words below. A test makes such a tool and tries all of it.
- **`Way`**, how a tool reads the hand in its own way, will have a default for everything. The cutter and pulling say what a pointer means; everything else about them is as for all.
- `Back` takes a clicked point away, not a step of the scene. With none left it ends the tool. Ctrl+Z in a tool is `Back`.
- Letters become numbers in the window (`ui::reckon` knows units); the crate gets numbers. So a script's or a test's hand has no text to write.
- **The strip** is made from the settings of the command, one control each, with its key; and, from the first tool with a limit on (piece 4), what the shape held a number to. The same strip shows for a drag that runs, for the last operation (`adjust_last`), and for a finished step that is clicked (`set_node_param`). Which of the three it is, it knows; nobody else has to. It closes when anything newer changed the scene.
- **The ring** is a list of commands with icons, in eight places, and a last-used row. Brushes and Add fill the same one.
- **A key that is tapped switches, one that is held lends.** Held means: let go after something was done with it, or after 0.3 s. One small type decides it from times it is given, so a test can.
- **By keys alone:** with *Shape* on, the arrows go from a handle to the next one that way in the view, Return picks it, then a tool's key, digits and Return. (Not Space: that is *Play*, and in one way of looking around it turns the view.) The words at the bottom say that the arrows walk handles now; without *Shape* they step frames, as ever.

**The short way for a drag.** The scene stays the truth; this only shows it sooner.

```rust
/// nodes
impl Engine {
    pub fn ahead(&self, scene: &Scene, time: Time, held: &Name, shown: &Name) -> Option<Ahead>;  // once, in a job, when the drag begins
}
impl Ahead {
    pub fn shown(&self, change: &Map, bench: &Bench) -> Option<Arc<[Data]>>;  // at each move
}
```

- When the drag begins it writes down the way from the held step to the node that shows the object, with all that comes in beside it, as the engine has it. At each move the nodes on that way do their work again, the very functions the engine calls, one after the other on one thread. Nothing is planned, no key is made, no thread is woken: that is what the long way spends its time on.
  *Changed when it was built.* The design put the new step in the place of the old one in the finished shape. That is wrong as soon as a later step asks the shape it stands on, such as a bevel or a cut that hangs on a face. This way they are asked again.
- It says no, and the drag goes the long way, when a node on the way takes longer than microseconds (a filter, a mesh, a mirror that cuts), when an expression looks at the held step, or when what comes in beside it is not worked out yet. A setting that keys or an expression say can't be dragged this way either.
- **Measured** in the cloud (one slow thread, the first of all cuts moved): 50 steps 0.015 ms, 500 steps 0.17 ms, 0.29 in 99 of 100. Getting ready 1.6 and 7.3 ms. The engine took 4.8 ms for 500, 9.3 in 99 of 100 (test 1a). So the side of a plate with 500 cuts can go the short way too; test 1b times that drag by name, with cuts that hang on it.
- When piece 4 keeps sizes along edges, `ahead` and the engine get them from one function.
- A test drags hundreds of steps of chance parts and compares every one with what the engine makes of the changed scene.
- An `Ahead` doesn't know which scene it was made of. Whoever holds it lets go of it when the scene changes under the drag, as when a script runs.

**The third clock.** A picture says which version of the scene its shapes are of, or which `ahead`. The clock starts at the input that made it and ends with the first picture that has it.

**What it does not settle:** snapping (piece 2), the cutter's outlines and pulling's ladder (each a `Way`), loops and boxes of parts (9), how a face is tinted on the card (with the window parts of this piece: by step and side in the picture engine, or from its edges drawn as lines).

### 2. Snapping, planes, cursor

*A person can* move, turn and size with handles in the view, put the 3D cursor or a work plane on any face, snap any tool to any point, edge, middle, face or center, and drop things onto the floor, or onto what is below or behind them.

Built, but for what is below: [DESIGN.md](DESIGN.md), *Picking and tools*. The names in the table became `tools/snap.rs` and `tools/gizmo.rs`, and the plane needed no part of its own.

*Left of it:* where edges cross a cut through the view, once there is one. *With piece 3,* because they are about drawing: the plane shown before the press, turned to the solid that made the face (`axes_of` in `window/snapping.rs` has both ways), its own dots and grid, distances to the edges. A new tool snaps as soon as it is in `TOOLS`: its numbers say how it lands.

*Passes if* every tool of the program snaps through the one part (a test lists them); the dot shown is where the thing lands, to the last digit, on turned and unevenly sized objects; an axis lock and a snap together keep the axis; Shift, Ctrl and both work in every drag; Escape gives everything back.

### 3. The cutter

*A person can* press a key, pick an outline from the ring, draw it on a face and see the real cut from the first pixel; set the depth, switch between cut, add, slice, intersect and mark, change every setting in the strip, and keep it with a click.

**Built:** the cut as one step that rides on its face, its command and its tools, with box, circle, equal sides, clicked points with arcs, freehand and one side of a line, the outline of a face, and what lies in an SVG or DXF file, with holes; cut, add, keep inside, slice with a gap, extract and make, or only mark a line, with the piece as an object; bands; to a depth, both ways, through, to the first wall and up to a face; bevels at the mouth, the floor and the corners; walls that lean and a floor that slopes; laid around a round wall; several objects at once; other objects and collections as cutters that stay objects, with swapping; begun beside the part; the last cut again with one click, own shapes, and any cut that is there as the next cutter; the body of the cut in the view, with both lines of a band; done on letting go, for who prefers it; cuts that stay last; a cut that leaves nothing or parts the object is said. How it works: DESIGN.md, *The cutter*. **Left:** outlines laid on faces that are round in more than one way; a material for what lies inside a mark.

Outlines: box, circle, any number of sides, clicked points with arcs, freehand, own shapes and what lies in a file. Several objects at once, through or up to a face, on curved faces, from the view. A cut that leaves nothing or that comes loose is said. The keys of BoxCutter come as a set to choose, beside our own.

*Passes if* every key of the old app's cutter and of BoxCutter's public manual has its control in the strip or a written reason; a cut drawn, changed ten times and given up leaves the file byte for byte as it was; the trial of cuts, now through the app, stays within 25 ms at 3840 x 2160; 50 cuts drawn by a script's hand give the same scene as 50 commands.

### 4. Bevels and seams

*A person can* bevel any edge, loop or corner they can point at, round or flat, see it grow, and never lose a wall to it.

**Built: bevels on picked edges.** How they work: [DESIGN.md](DESIGN.md), *Shapes* and *Picking and tools*. They need no table of sizes that the card reads: each edge is a solid with its sizes in it, so nothing was changed in how a seam is worked out. A shape without them is drawn by a program that doesn't know them.

*Not as designed:* a bevel on a picked edge is held back by the walls its step finds, not by those of later cuts. Along its edge a size changes by at most 1 mm in 4, so a round gets smaller before the place that holds it back. Edges between walls that bend, as in a twisted shape, get none and say so. Where five or more walls meet, a bevel ends squarely. The wall of an outside edge that an earlier step beveled leaves a sliver at the foot of an inside edge beveled in a later one; both in one pick fit.

*Left of it:* the seam of a cut going by the edge (*Seams*: today's rule stays until a way is found that is as quick at thin walls); a small bevel on everything; all bevels changed at once; a profile, a size typed for places along the edge, an angle; the stretch that is held back marked in the view.

*Passes if* test 2 holds in the app, with these limits where the trial missed it: flat bevels in pockets shallower than they are may differ from the old look, in the new kind of step only; no ray through at the shortened steps near a seam, on 1,000 chance slivers; in crowded parts no more middles of walls go than in the trial (10 of 9,600), and none between faces square to each other. A wall between two beveled cuts stands at every thickness, whichever was made first, in the drag too; a bevel keeps its size to the end of its edge; sizes measured on the shape are those typed, within 0.001 mm, or the strip says what they were held to; cuts with equal sizes give the same shape in whichever order they were made, within 0.05 mm, and with unlike ones only the edge between them follows the later cut; old scenes look as they did.

### 5. Pulling points, edges, faces

*A person can* grab a face, an edge or a corner of any solid and pull it, and the solid follows and stays adjustable.

The first two rows of the ladder and all tools on faces of solids: push, inset, extrude, offset several, tilt, replace, remove and heal; exact lengths and angles by typing; pins.

**Built:** a face, a corner or a rim of any solid by a drag, by *G*, by typed numbers and by a script (`pull`), and the same for the walls, the floor and the corners of a cut, and for the points and sides of a drawn outline. What is picked goes together. Extrude (*E*) and inset (*I*) of flat faces, one or several, out, in and through, as one step. One edge of a box by itself, for which the box becomes a drawn outline. Offset (*Alt+S*) and tilt (*R*) of flat faces, with the walls beside them carried on, as one step. *Delete* on a face takes away the cut, block or tilt that made it. How it works: DESIGN.md, *Pulling*. **Left:** replace; pins; the old names for scripts.

*Passes if* choices 2 (the plain drag), 3, 4 and 5 do what they say, one test each; a box pulled by an edge is the same solid as before at every place but the moved faces; a removed bevel or pocket leaves the face whole; an extrude given up leaves nothing behind; the cube's try is ready for the owner.

### 6. The step list

*A person can* click any place of a part and get the step that made it, change its numbers, move it, switch it off, put it elsewhere in the order, copy it to other objects, and see in red what lost its place.

*Passes if* each row of M-004 holds; a step in the middle of 500 changes the picture within 25 ms; reordering says before what it would break; *Apply* says what is given up and undo brings it back; every step the old app's scenes hold opens in it.

**First part built:** the list with moving, copying, repeating, deleting, naming, switching off and searching, and the way from a click in the view to the step. How it works: DESIGN.md, *The step list*. **Left:** red for a step whose face is gone, with *Attach Again*; off in the view or in renders alone; the part as it was after a step; *Apply* with a way back; what each step costs; the 25 ms on a real card.

### 7. Cages

*A person can* pull any corner anywhere, and build with loop cuts, outlines that split a face, and curved bridges.

Flat cages. The first thing merged into it is one corner with the key for giving, the fold and the red crossing, because the owner's first tries need them.

*Passes if* choices 1, 2 (that corner alone) and 6 do what they say, one test each; cuts, bevels, strokes, measures and pins on a box hang where they hung after it became an outline, a cage, and a box again; cuts and bevels after a cage measure what was typed; on chance cages with crossings, inside is what a slow count of windings says, in the picture, the cut and the weight (and the export, once 26 is there), and the crossing is red; every tool leaves a closed solid closed; on the 4090, the whole way with scene and nodes, a corner dragged in a cage with sharp edges stays within 25 ms in 99 of 100 pictures at 192 triangles, and at 768 within 25 in the middle and 33 in 99 of 100, turning the view too; a cage of 12,288 can still be pulled.

**First part built:** a corner or an edge of a box or of a drawn outline goes alone with *G*, its faces fold and *F* turns the fold, a crossing is red, and *Back to a Box*. Points, edges and faces of a free shape are pulled alike. How it works: DESIGN.md, *Pulling*. **Then:** loop cut and Add a Section, by hand and in scripts. **In place of a knife:** the cutter draws any outline on a flat face or a round wall, and what is inside is a face that can be pulled (DESIGN.md, *The cutter*). **Left:** extrude and inset on a cage; only what is near the hand worked out anew; the speeds on the 4090; the old names for scripts.

### 8. Origins, copies, order among objects

*A person can* put an object's origin on a corner, hole or side by hand, align, spread and scatter objects, repeat a copy, separate a part of a shape, and drag things under a parent.

*Built so far:* origins (O-008 to O-011, O-016, O-019); copies, rows, rings and mirrors (O-082 to O-084, O-088, O-135, O-136). In line, spread out, turned towards a point, by chance, places alone, parents alone, copied places, where new things stand, and Separate (O-003, O-075, O-086, O-090, O-091, O-093 to O-096, O-109, O-137). Face to face by two clicks (O-092), a constraint turned off without a jump (O-128). Separate by material comes with materials on faces. Copies along a curve and as one object that keeps its count come with arrays. Following a face, an edge, a point or a hole of a solid, for objects and for origins (O-009, O-102): DESIGN.md, *Following a part*. Driven numbers look driven (O-122). Objects near what moves, turns or is sized go along (O-097): DESIGN.md, *Pulling along what is near*. A row of the scene list is dropped on a setting that takes an object (F-076). Moving the source of copies and leaving the copies (O-134) is *Leave Children* on move, rotate and scale.

*Passes if* setting an origin never moves anything a person sees, also in a turned, sized and mirrored family; Separate and Join give back the same picture; ten copies made by repeating stand in equal steps.

### 9. Picking many parts

*A person can* pick loops, rings, everything like this one, everything that is flat with it, grow and shrink, paint a pick, and keep it under a name.

*Passes if* a pick made by a rule on a chance part is the one worked out by going through all its parts; front only takes nothing hidden; 50,000 parts are picked by a box in under 50 ms.

**Built.** How it works: DESIGN.md, *Picking and tools*. On four cores in the cloud a box over 51,776 parts takes about 33 ms, front only 35 to 43. The first question about such a shape takes about a second more, while its parts are worked out. Left for others: a pick that fades out with distance comes with pulling (pieces 5 and 7, M-039), weights in a named pick with piece 19, *like this one* by material with the pieces that put materials on faces.

### 10. Patterns and mirrors

*A person can* repeat cuts in rows, rings, along an edge or over a face as one step, leave out or change single copies, and work on a part that is mirrored while they work.

*Passes if* a changed copy keeps its change when the count grows; the middle of a mirror has no seam and no doubled edge; 1,000 copies cost the drag no more than one.

**Built.** Rows, grids and rings of any steps that cut or add, along edges and over a face, as one step, by V while cutting, by a drag or by a command, with copies left out, moved, turned, sized or deepened. Mirrored parts that are worked on from either side, and cuts that are mirrored while they are made. How it works: DESIGN.md, *Patterns* and *Mirrored parts*. **Left:** the line of a pattern follows its face but not a new outline of it; a slice of the part repeated around an axis (C-146); bevels of edges picked by hand (piece 4) aren't repeated; drawing the path of a pattern by hand.

### 11. Lines, slots, holes, hardware

*A person can* draw a panel line along edges or freely, cut slots, vents and real holes for real screws, and drop in bolts, rivets and small parts that ride on the face.

**Built:** lines and slots as kinds of cut, clicked point by point with arcs, closed on the first point or with round or flat ends; square, V or round; straight in, or following the surface over edges and round walls, or round the whole part; pulled point by point; lines beside the edges of picked faces; crossings closed. Holes, screws, rivets, vents, panels and handles in metric and inch sizes, dropped, drawn as a box, or along edges, and moved along their face by hand; threads as real ridges when asked for. Kit pieces: parts of one's own, kept with a picture, found in a box, put on a face with a click, joined or cut in, bent around a round wall, and swapped for others. How it works: DESIGN.md, *The cutter*. **Left:** points where kit pieces snap to each other, and walls filled with them; paint and sculpted shapes in a kit piece; greebles; a material of its own for a screw; shading only; a line where two shapes cross; thin lines without breaks when seen from afar in Solid; moving from one face to another; round bevels on lines that follow the surface.

The old Slot, Panel Line and Plug as kinds of cut. Panel lines may stand as shading only, and be made real by a switch.

*Passes if* lines that cross or end are closed; a thread and its nut fit by the standard's numbers; what the old commands made can be made, and looks the same.

### 12. Curves by hand

*A person can* draw and shape curves with one tool, on a plane or on a surface, with handles, thickness, tilt and caps.

**Built:** the curve as points with handles, size and tilt, and all that is done to them, as commands (DESIGN.md, *What hangs*): the old app's answers, drawing a line that the hand made, adding and taking out points without a change of the curve, bending, splitting, joining, turning around, smoothing, laying flat. **Left:** the tool in the view; rounded and cut corners, offset, trim and mirror; ends that start or stop part way, a curve for the thickness; flat curves filled with holes; picking along a curve; curves that stay on a surface when it changes.

*Passes if* a drawn curve stays within the width of a pixel of the hand at the detail chosen; joining, cutting and turning around keep handles, thickness and keys; the old curve commands give their answers.

### 13. Solids from outlines; hollow; bend

*A person can* pull, spin or sweep an outline, change the outline later, hollow a part with walls of a typed thickness, and bend, twist and taper it within limits.

*Passes if* a wall measures what was typed wherever there is room and says where there is none; the old app's answers for each kind; a bend's limit leaves the rest of the part untouched, exactly.

### 14. Text and logos

*A person can* cut letters or a logo into a part, or raise them, change the words later, and use any font and sign.

*Passes if* letters 1 mm high are crisp at 4K; a changed word keeps place and depth; an SVG with holes comes in as drawn.

### 15. Parts and welds

*A person can* build something of many parts that fit: panels with gaps, ribs behind them, hinges, bolts, welds between them, take it apart in the view and check what touches.

*Passes if* the 18 old commands give their answers; the 0.1 mm the old app leaves between parts is a setting that is seen; the check names every pair that overlaps in a chance pile and none that doesn't.

### 16. Measure and check

*A person can* measure between any two handles, keep a measure in the scene, type it to change the shape where the shape allows, and have thin walls, slivers, holes and bad facing listed and framed.

*Passes if* measures on chance solids agree with a formula to 1e-9 of their size; a check of a part of 500 steps runs beside the window and can be stopped.

Built: rulers in the scene and the Measure tool (DESIGN.md, *Picking and tools*). Also sizes of what is picked, typing a ruler's number, Check Shapes, and in the Overlays menu Statistics (points, edges, faces, area, volume and weight of what is picked), Stripes, and Front and Back of Faces. Left out for now: lines that stand on faces and points, how smoothly two picked faces meet as a word, turning faces around (comes with opened files), thin walls and slivers of meshes, meshes that cut through themselves or others, and repairs that happen by themselves.

### 17. Brushes and strokes

**Built:** the crate `strokes`, all that sculpting and paint stand on (DESIGN.md, *Brushes and strokes*). **Left:** the pen's pressure and tilt from Windows; all settings of a brush in one place, with a strip to try them; brushes in the person's folder; pictures as tips.

*A person can* use a pen with pressure and tilt, size the brush by a drag, steady it, mirror it, shape its tip, save it, and find it again.

*Passes if* the same recorded hand gives the same dabs at 30 and at 240 pictures a second; fast strokes have no gaps; mirrored dabs are each other's mirror to the last digit; a brush changed later changes no old stroke.

### 18. Sculpting

*A person can* sculpt on any solid, finer where they work finer, and still change the solid below.

The weight of a stroke runs out inside tiles that still hold whole distances, so no tile changes its kind where the stroke can be seen.

Draw, clay, grab, smooth, flatten, crease, pinch and trim in sight; the old app's other brushes in the search. Moving and turning a part, whole-shape filters, taking a sculpt off as an object. Claw, sword, mace, fist and branch, shaping only.

*Passes if* test 4 holds in the app; a stroke next to a sharp edge leaves the edge sharp, and one over it leaves no crease; undo of 100 strokes gives back the same bits; the file opens as the same shape on another card without playing a stroke; a scene killed in the middle of a stroke comes back without that stroke at worst; the strokes of the old test scenes give the old shape within a named difference.

**Built:** what a sculpt is kept in, the crate `sculpt` with 37 brushes that shape (claw, sword, mace, fist and branch among them, and all of the old app's), the step *Sculpt* of a part, which also plays the old app's strokes, the finished tiles in the file and in the session, and sculpting by hand in the 3D view: the ring, size and strength by the mouse, the pressure and the eraser of a pen, mirrors, and taking a sculpt off as an object (DESIGN.md, *Sculpting*). **Left:** sharpening, evening and rounding a whole shape (rounding edges, smoothing, blurring, growing and bumps are steps already).

### 19. Masks, groups, sculpt layers

*A person can* protect parts, hide them, work in groups, keep detail in layers with a strength, and make a shape even again.

*Passes if* a masked place does not change by a bit; a layer at strength 0 is the shape without it, at 1 the shape as sculpted; a made-even half is the other's mirror exactly.

**Built:** the steps *Sculpt* as layers with a strength; the Mask brush, which paints what other brushes leave alone, its eraser, and turning a mask around (*Ctrl+I*) or taking it off (*Alt+M*); moving, turning and sizing what is not masked, with *G*, *R*, *S*, or the arrows and rings of *Transform* beside the brushes; the Project brush and *Project Onto Objects*, which take the surface onto the other objects that are picked, as far as a greatest distance, and follow when those move. **Left:** blurring, growing and shrinking a mask (P-046), masks by shape (P-047) and from the surface (P-048); a copy of what is not masked, or pulling it out; groups, hiding and made-even halves.

### 20. Paint layers and rules

**Built:** the nodes of layers, folders, filters, masks, rules and textures (DESIGN.md, *Paint*), held to the old app's answers; objects that carry their paint, drawn by the picture engine over any material; strokes and paths as layers, the old app's too; strokes that go with the faces they were drawn on; rules that find edges, cracks, what is open and what is thin; the Layers panel: order, folders, masks, blending, one alone, copies here and on other objects; painting by hand in the view with six brushes, color and eight other things a stroke can paint, an eraser and mirrors; masks painted the same way; Blur and Sharpen; one channel or mask looked at alone. **Left:** painting by hand on what is made of points and faces; many objects with paint of their own (1,000 of them take 0.75 s a change, because their materials are made anew); `mask_data`, `tex_data`, `mask_feature`, `mask_feature_id` and `mask_flood`; the old app's Smudge, Soften and Clone; its tips *spatter*, *grain* and *chalk*, which are laid round until pictures can be tips; in the panel: small pictures of what a layer has and of its mask, merging layers, a mark on those that are shared; test 6.

*A person can* stack layers of paint, pictures and rules such as edge wear, dust and drips, with masks, and change any of them later.

The old 23 `mask_*` and 16 `tex_*` types are nodes with their answers.

*Passes if* test 6 holds in the app; every blend mode has its formula's numbers; paint stays in place through a cut, a resize and a mirror of the shape below; a layer copied to an object of another size keeps real sizes.

### 21. Paint tools

*A person can* spray, stamp, fill, smear, clone, write and project pictures on anything, and take a color or a whole material from the view.

*Passes if* no seam shows where two solids or two faces meet; painting only what is visible never touches what is not; a picture edited here can't be lost by closing.

### 22. Layers with thickness

*A person can* paint primer, paint and mud on metal, scratch through to what is under it, cut the part and see the layers in the cut, and wear paint off at the edges.

*Passes if* test 5 holds in the app; a scratch 0.1 mm deep in 0.2 mm of paint shows paint, one of 0.3 mm shows metal; weight changes by the layer's own; the painted window is ready for the owner, and its layers have what stage 5 needs to flake them.

### 23. Materials by hand

*A person can* drop a material on an object or a face, choose a finish, see it before it is kept, read density and strength, and switch between the simple panel and the nodes at any time.

The old app's four places for a material become the one of stage 3's piece 5; here is the hand, and the step that brings old scenes over.

*Passes if* panel and nodes show the same numbers after any change in either; every material of the old strength table is there with its numbers; old scenes keep their looks.

### 24. Library and links

*A person can* save anything into one library, find it by picture and words, drop it on a face, link it, change a linked one on top, and see what uses it.

*Passes if* a thing in the library that is moved, changed or gone is said and never breaks a scene; changes on top survive a new version of the source or are marked; two running copies of Orrastra see the same library; deleting asks when something uses it.

### 25. Import

*A person can* drop any usual file on the window and get it in the right size, the right way up, with its names, tree, materials and UVs, and bring in a newer version later.

**There now:** glTF, FBX and OBJ, as one object or parted into all that are in the file (DESIGN.md, *Model files*).

*Passes if* a set of free files from other programs opens with a list of what was left out that is complete; a broken or huge file ends in words and can be stopped; a newer version keeps paint, materials and places.

### 26. Export

**After launch.**

*A person can* export what is picked, visible or marked, for Blender, film and games, and do the same again with one key.

*Passes if* a file read back by Blender's own importer has the same sizes, axes, names and sharp edges; the surface is within the error asked for; a full disk leaves the older file whole.

### 27. UVs, quads, retopology

**After launch.**

*A person can* get clean quads and UVs in an export without asking. Nothing of it is done by hand.

*Passes if* no UVs overlap; density is even within a named limit; quads follow sharp edges on the 20 parts of test 7.

### 28. Cameras by hand

*A person can* look through a camera and move it by hand, click what should be sharp, choose a lens from a kit, see guides and crops, and keep views.

*Passes if* a locked camera never moves; focus by a click lies on the clicked place; what lies in the frame of a chance camera is what a render shows.

### 29. Lamps by hand

*A person can* aim a lamp by clicking where its light, shine or shadow should fall, look through it, solo and mute it, and change many at once in one list.

*Passes if* on chance scenes the shine lands on the clicked pixel, on what that pixel shows; an aim that something blocks says what; the look stays when only the distance changes.

### 30. Rigs and looks

*A person can* save a set of lamps with what they are aimed at, put it into another scene in another size, and keep several looks of a shot side by side.

*Passes if* a rig sized to a scene twice as big gives the same picture there; switching looks changes nothing else.

### 31. Light from a photo

*A person can* give a photo of a thing, line up the camera, and get lamps they can grab that light the scene like it, the best few answers side by side, with AI off.

The camera first (the old Camera Match), then a first guess, then the engine's own renders compared with the photo. Strengths come from stage 3's layer for each lamp; places by trying, since a shadow's edge can't be followed backward through the code.

*Passes if* on renders whose lamps are known the light comes from within 10 degrees; marks for "ignore this" are obeyed; stopping keeps the best so far. **Found pictures and film stills** are judged by the owner by feel.

### 32. Reference pictures, looking at one thing

*A person can* drop pictures into the view, set their size by a known length, lock and fade them, draw notes, show an object alone or in front, and get back.

*Passes if* what is shown alone comes back exactly as it was, several levels deep; pictures never render unless asked.

### 34. Soft shapes and clay

*A person can* switch a cage to soft, with a crease on any edge, and lean, taper or swell a whole part, round ones too, as if it were clay.

*Passes if* a soft cage drawn at 4K shows no flat pieces; it joins and cuts like any solid; the bend ends at the surface; a bevel made after it is within 1 in 100 of what was typed.

### 35. Describe it, and variants

*A person can* say what they want of what is picked, look at a few suggestions in the view, and answer yes, no or more like this; or spread a setting by hand and pick from the row, with AI off.

*Passes if* a suggestion that is refused leaves the file byte for byte as it was; one that is taken is ordinary steps and one undo; a suggestion that names something that is gone says so.

### 33. The owner's three tries

The page of short tries, the cube, the panel's race and the painted window, each with its clock and its file kept. The race's other side is the recording chosen as said in *Feel, and who judges it*.

*Passes if* the owner says so.

## What this stage settles of DECISIONS.md

*What a bevel does to a thin wall* (settled: *Seams*; built by 4); *Assets in files of their own* (24); of *Is a shape drawn straight from its recipe?* the part "cuts into shapes that are not recipes" (7 for cages, 18 for sculpts, with stage 3's piece 11). Left as they are: whether a stopped node starts again by itself, and the owner's word on Alt in settings.

## For the owner

Four of the five questions were answered on December 31, 2026, and stand in the choices: a wall beside a big bevel stays and the bevel gets smaller; real damage comes in stage 5; handles light up only with *Shape* on; the panel's race is run against a published recording. The one left has a default that is built until they say otherwise.

| Question | Default |
| --- | --- |
| Try the cube and the panel as soon as group A is in, or everything at the end? | As soon as it is in; nothing waits |

## What could prove this wrong

| If | Then |
| --- | --- |
| Scene, nodes and the hand-over take more than their 5 ms (1a: yes, with 500 steps) | The foundation's three cures, and the tool feeds the view directly; the scene follows. When the drawing misses, see *The hand* |
| It keeps up and still doesn't feel right | The owner's first build says which of the six tries; that is changed before group B builds on the same frame |
| Sizes along edges cost too much in a drag, or tear | In the drag no size is made anew until the hand rests, and the strip says so; if they tear, a wall is only promised beside one cut |
| Cages of more than 768 triangles are wanted often | The four steps in *Pulling*, the card's own ray hardware last |
| Handles light up that nobody wants, or flicker between neighbors | Fewer kinds at once: points only near a point, the rest by the keys 1, 2, 3 |
| Changing a solid's kind under the hand surprises (box to outline to cage) | The kind is changed only with the key for giving; a plain pull changes numbers only |
| Playing strokes again after a change below takes minutes | It runs beside the work, the last result stays; *Apply* cuts the tie to what is below |
| The difference to the shape below gets too steep to draw | Whole distances in those tiles too |
| The panel is not faster than in BoxCutter | Our own recording, beside the published one, says where the time went; nothing else of group A counts as done |
| 36 pieces wait for one another | A is complete without B and C, and each of B and C ends in something that can be tried |

## Looked at (December 31, 2026)

The pages were read through a tool that answers questions about them, so details can be missing. What could not be read is named.

- **HyperCursor** 0.9.22 (October 2026, notes of its versions): cuts from the box, the face, the cursor or the screen; a limit for depth and width that shows where the back of the cutter comes out; "minimize" so a cutter doesn't stick out; sliding an edge along the faces beside it; pushing a face with a key for the opposite one too. It works on meshes with modifiers. Taken from it: showing the far side of a cut, and pushing two opposite faces.
- **MESHmachine** 0.21 (July 2026): the point of it is to change, take off and turn around bevels after the fact. Here a bevel is a step, so that is what clicking it does.
- **BoxCutter** 26 "Stiletto" (2026): what changed in it could not be read; its shop page and a review name box, circle, polygon and own shapes, cuts, slices, insets and joins, live until finished. Its public manual is older. So the race is run against the real thing and not against its manual.
- **Plasticity** 2026.2 (October 2026): a failed cut shows in red where it failed; dragging twice adds up in one total; packs of assets that can be put back to their source. Its constraints are lost when the file closes; ours are in the file.
- **DECALmachine** 2.17 (July 2026): panel lines as shading that can be made real, and trims. **Substance 3D Painter** 12.0 to 12.2 (March to December 2026): layers that flatten what is below, warps, fills by polygon. **Blender** 5.3's sculpting (its release notes): brush hardness and spacing to choose, masks by angle and hollow in more modes.
- **Fields in Blender:** Chisel (2026, paid) and a fork with fields as a kind of object both draw solids by their distance with joins and bevels. Neither says that points, edges or faces can be pulled, nor that it sculpts. People ask Chisel's maker for control over where a bevel goes.
- **RT-Sculpt** (arXiv 2612.25433, December 2026): edits as a difference on a field that stays as it was, new strokes as formulas, old ones in stored distances. Only the summary could be read; its cell sizes, card and limits are unknown to us.
- **Quads:** AutoRemesher 1.0 (MIT since July 2026) and QuadWild with BiMDF (GPL-3.0) are both free and fit; which keeps sharp edges is test 7. **UVs:** xatlas (MIT). **USD:** the Rust crate `openusd` 0.9 (November 2026) reads and writes all three forms; it is MIT, but one of its files has another licence that has to be cleared first. Not looked into: FBX and Alembic.
- **A round that eats a thin wall:** one search. It found older work that blends by the angle between two surfaces ("A gradient-based implicit blend", 2013; not read) and nothing newer. The rule above is our own.
