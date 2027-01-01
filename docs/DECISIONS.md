# Decisions

What is settled in the code and why, newest last, and what is still open. Change an entry when it stops being true.

## Settled

- **Vulkan through `ash`, version 1.3** (stage 0). The plan wants one Vulkan device for the window and the 3D view, and Slang makes
  Vulkan programs. `ash` is a thin, complete binding and hides nothing we will need, such as ray tracing.
- **The window is made with our own toolkit** (stage 1, the owner's choice on December 30, 2026, after both were built): `crates/ui`, `window` and `app`. The other one, with Qt
  Quick, stays in pull request 6 and is not merged.
- **Any thread may use the `Card`**; it lets one at a time at the queue. `Screen` takes a window's raw handles and makes its own surface and swapchain (stage 0).
- **A thread of its own draws** (stage 1). The window's thread hands `Painter` what to draw and never waits for the card or the screen.
- **A 4K screen is the normal one** (stage 1, the owner on December 30, 2026): most people will have one. Speed goals hold at 3840 x 2160, the speed trial
  opens a window of that size, and text and controls follow the screen's scale in Windows.
- **One picture at a time goes to the screen** (stage 1), so the hand is seen as soon as can be. Pictures that wait in a line look smooth and are old.
- **In stage 1 Slang is compiled when Orrastra is built**, by Slang's own release, pinned by checksum, and doesn't ship. The
  drivers' own step from SPIR-V to the card remains, and is not measured on a real card yet. What this leaves open is below.
- **All programs share one layout, buffers are reached by address, images by number** (stage 1). No code to connect each program, and the same
  way in for every part of the app. It needs features every desktop card with Vulkan 1.3 has.
- **Programs on the card, and what they are told, are trusted** (stage 1). A program uses the addresses it is told as pointers, and nothing checks them: a wrong
  one, or one of a buffer dropped before the work began, can crash the app or spoil other data, from safe Rust. That is the price of the line above. The rule that
  makes it acceptable: only code built into Orrastra reaches the card (`gpu::code!` is the one way to get a program), and a number from a file or a script is never told as an address.
- **All images stay in Vulkan's GENERAL layout** (stage 1). Simpler by far; what it costs on a real card is to be measured with the picture engine.
- **Lavapipe (Mesa) is the software driver for tests** (stage 0). It has all of Vulkan 1.3 and ray queries, and the old app
  tested on it too. It proves correct results, never speed.
- **Three automatic jobs, side by side** (stage 1). Windows builds the real program, opens its window and looks at the screen. A second Windows job
  runs the tests. Linux runs the style and warning checks and Vulkan's own checker.
- **A view the card is too slow for has fewer pixels while it moves** (stage 1) and gets whole once it rests, in strips, so the window goes on answering.
- **A window that is covered draws about 10 pictures a second** (stage 1): the painter waits up to 0.1 s for the screen to show each.
- **A press, a key and a letter are each answered where the mouse was at that moment** (stage 1), also when many come before the next
  picture (`app/src/hands.rs`). On a slow card a click would otherwise land where the mouse is by now.
- **The Windows clipboard is our own few lines** (stage 1): the usual crate brings a licence that is not in `about.toml`.
- **Saving writes our own file, `.orrastra`** (stage 2). The old app can't open it. An old `.orrun` is never changed, so both apps go on side by side.
- **Picking alone is no undo step** (stage 2). It has a short history of its own, *Previous Selection*. Blender makes it a step, which eats up undo.
- **Undo stops where a scene was opened** (stage 2), as in Blender. New and Open ask about unsaved work instead.
- **S scales the object, not the shape's size** (stage 2). A bevel is scaled with it until *Apply Scale*, as in Blender. The choice on the tool itself comes with the tools of piece 14.
- **`leg` and `Leg` are two names** (stage 2). A name that is taken gets `.001`, also when a script gives it.
- **An object without a material shows the scene's default one** (stage 2). Its record says nothing then. Materials come with the stage that builds them.
- **An old object with a motion or a used shape keeps its place in the shape** (stage 2): its own place then starts at zero, and its origin where the old app turned it about.
- **Clicking a switch of something picked sets all that is picked** (stage 2), Shift adds all that is in it, Ctrl isolates a collection. Blender wants a key for the first.
- **Hiding a parent hides only the parent** (stage 2), as in Blender. Shift on its eye takes the children along.
- **Deleting a collection keeps what is in it** (stage 2): it goes to the collection around. *Delete Hierarchy* takes all, but for what is in another collection too.
- **Licences are read from the parts themselves** (stage 0). `cargo-about` writes the list that ships with each build, and stops the
  build at a licence not in `about.toml`.
- **When a node's result is "the same" as the old app's** (stage 2): the limits are in DESIGN.md, and a test holds every node to them.
- **Results are known by a key and data by its sum, both 256-bit BLAKE3** (stage 2). By chance two never meet, and it is fast enough to name every block.
- **Sines and cosines of shapes come from `libm`** (stage 2), so a shape has the same numbers on every system. Each system's own differ in the last digit, and a key or a kept result would too.
- **A shape that needs a mesh to be drawn shows details down to a 320th of its size** (stage 2). Finer ones took seconds and memory for a picture that stage 3 replaces. Clicks and origins ask the shape itself.
- **A shape without an end is shown 50 m to each side of the middle** (stage 2), less for thin walls. It is still endless for cuts.
- **A file that a node reads counts as changed the next time something asks for that node** (stage 2). Nobody watches the disk yet.
- **What a value wire carries is a formula, not numbers** (stage 2), as in the old app and Blender. It costs a list of steps and saves a column for every node in between.
- **Results on the disk are packs and a small log, no database** (stage 2). They are compressed with zstd at its quickest, and only when that saves a tenth: plain numbers hardly get smaller.
- **Clearing the cache leaves 15% of the drive free, or 50 GB where that is less, but what is needed right now may use more** (stage 2), down to the last 1 GB. Stopping someone's work on a drive that is 86% full helps nobody.
- **A lost graphics card is replaced by the painter** (stage 2), on its own thread: it lets go of everything, opens a card again and
  draws the newest picture. Something else that the driver refuses is tried once more on a new card too, because drivers don't agree on what they say after a reset; the same answer a second time within a minute, or three
  losses, end the program, so a mistake of ours can't hide behind it for long, and the person is told each time. How it works is in DESIGN.md.
- **What is lost stands as a box in its places** (stage 2), 0.2 m high, with its name in the view. Other things keep their places and what they are. Blender drops the copies.
- **Copies made real are a thousand million points at most** (stage 2). Past that the node says so and asks to keep them as copies, before the disk fills up.
- **A whole number that goes through a formula has 32 bits as a number with a point** (stage 2), as in the old app: from 16.7 million on, neighbors come out the same. Row numbers of our own and ids have 64 bits.
- **A scene is readable text, and only big data goes elsewhere** (stage 2). A small change to a scene with 1 GB of data then writes a small file, and older versions cost little.
- **Data is never deleted by itself** (stage 2). *Clean Up* shows what nothing uses and asks. Blender drops unused things at a save, which has cost people work.
- **A scene sent as one file is unpacked when it is opened** (stage 2), into a folder beside it, and one goes on there. Saving inside a zip would write all of it each time, and two copies of one picture would go their own ways.
- **An older version opens without a name** (stage 2), so saving it can't take the newest one's place.
- **Only the clipboard of Windows has our own format** (stage 2), with names as text beside it for other programs. Elsewhere the text is the piece itself, because our crate for it knows only text.
- **What is pasted stands where it stood** (stage 2), as in Blender, and goes into the active collection.
- **One work for the card takes less than a minute** (stage 2): one that takes longer counts as a lost card. Long work for the card is handed over in pieces.
- **What a crash could cost is kept beside the person's file, never in it** (stage 2): in the local app folder of their PC, which no cloud folder copies. Closed sessions stay seven days, so *Don't Save* by mistake can be taken back.
- **A journal of changes in our file's own form** (stage 2), one line of text for each step, and not a database: it can be read by eye, a cut line costs only itself, and it is written by adding to the end.
- **Orrastra doesn't hold up Windows when it shuts down** (stage 2). It writes for four seconds at most and lets it go on, because nothing is lost and the next start offers it.
- **The person's scripts and add-ons are not shut in.** Python can't be: what an add-on says it uses is checked by an audit hook, which finds mistakes and stops nobody who means harm. The window says so before one is
  installed. What an AI writes gets a real wall.
- **Scripts of an AI run in Monty, not in a Python that is shut in from outside** (stage 2). A fence around Python has holes that depend on the system; a language that has no word for a file has none. It has no NumPy and only a part of Python's library, and says so. If that turns out too little: our Python in a Windows app container.
- **An AI that names a file outside the scene's folder asks each time** (stage 2), and there is no "always". The question names the files, not a folder.
- **An AI program gets *Change the Scene* at first** (stage 2), because turning AI on is already a yes, and each step can be taken back. Tools of add-ons need a yes of their own.
- **Three more licences for the wall** (the owner, Dec 30, 2026): Python-2.0.1, BlueOak-1.0.0, Unicode-DFS-2016. All free, and fit for the GPL.
- **Trust hangs on a script's text, not on a folder.** So there are no trusted folders, and no exceptions to them.
- **Names of tools and inputs stay.** `core/tests/names.txt` lists them, and the test fails when one goes. One that has to change keeps an old name that still works.
- **The layout of panels and windows belongs to the person at a PC, not to the scene** (stage 2), unlike Blender: opening someone else's scene moves nobody's panels, and it depends on the screens that are there.
- **Closing the last panel of a kind in the main window hides it in its place** (stage 2), so N, Shift+F3 and Shift+F4 bring it back where it was.
- **A number that has keys and is changed gets a key at this frame** (stage 2), whether it was typed, dragged or set by a tool. In Blender that is a switch, and without it the change is gone at the next frame. A setting without keys never gets one by itself.
- **Curve modifiers have three bounds** (bug hunt after stage 2). A Spring or Lag counts at most 10,000 frames, a Smooth is at most 1,000 frames wide, a Noise at most 32 deep. A scene that holds more keeps its number in the file and is worked out with the bound, because beyond them one number took seconds.
- **A scene that says it ends at frame 0 has no range yet** (stage 2), as in the old app, and plays 0 to 240.
- **The card itself decides whether a picture of the view is drawn whole** (stage 2), by its own clock, in the middle of the work. A guess
  from outside comes too late or is wrong; a card without a clock draws all of it.
- **Turning is about what is under the mouse, and zooming goes to it** (stage 2), unlike Blender as it is first installed. Both can be switched.
- **A click on the same spot goes to what lies behind** (stage 2), also with a quick second click, as in Blender. A box takes also what is hidden behind other things, until stage 4 brings the switch.
- **Shift and a click has Blender's three cases** (stage 2): picked too, made the active one, or taken out. Ctrl and a click turns one around. Dragging with Ctrl draws a lasso; only a Ctrl pressed after that takes away.
- **The middle button turns the view while a tool runs** (stage 2). In Blender it also chooses an axis there; X, Y and Z do that here.
- **While typing, an axis without a number stays where it is** (stage 2), and one number sizes all three.
- **A change in the settings goes to all picked objects** (stage 2); with Alt held only to the active one. Blender does it the other way round (Alt means all). Ours is what the
  panel says it does: it names how many objects change together and shows "differs" where they do. For the owner to try.
- **Typing sets the same for all, dragging keeps their distances** (stage 2). Lengths that can't be negative keep their proportions instead. `+=` and `*` work on each one's own value.
- **Settings change picked objects that are hidden too** (stage 2), as the scene list does, and the panel says how many those are. Tools in the view leave them alone.
- **Sums are rounded to 14 digits, angles to 12** (stage 2), where a tool writes a place or a size: that takes away the dust of adding (0.1 + 0.2) and keeps everything anyone can see, kilometers out too. Before, it was 12 for all.
- **A text with a backslash before a letter other than n or t is a piece of a Windows path** (test on a second PC after stage 2), and is taken as it is; the old app did so only from the drive on. In a
  piece like `\new` alone nobody can tell, and it stays a new line: `/` or `\\new` says the folder.
- **Values in a scene are always meters and degrees** (stage 2). The scene's units only say how they are shown and typed, so changing them moves nothing.
- **Typing dimensions changes the scale** (stage 2), as in Blender, and never the sizes in a shape's own steps.
- **A preview of a node is no part of the scene** (stage 2) and no undo step, as Blender's viewer would be. So nobody saves or renders one by mistake. *Make It the Object's Shape* is the step that changes what an object shows.
- **Shift+D leaves nothing behind when it is given up** (stage 2): Escape takes the copies back. Blender leaves them on top of the old ones, where nobody sees them.
- **Cards hold all settings, and the sidebar the same once more** (stage 2, the owner's wish): the old app had them only beside the canvas.
- **The small picture is off until it is switched on for a node** (stage 2). It needs the whole result, where the counts need only its facts.
- **Node cards keep their body and colored head at every zoom.** Words turn into lines when they are too small to read (owner, 2026-12-30, from pictures).
- **"The same" as a picture of the old app is a limit on how different the two look** (stage 3), by FLIP: its mean, its 99th of 100 and its worst tile.
  Not pixel for pixel, for the engine is another one. Each of the nine finals has its own limits, from its own grain (`tests/old-app/README.md`).
- **FLIP is written here, in Rust** (stage 3), and a test holds it to the numbers of NVIDIA's own program. The bindings to that program need a C++
  compiler, and the flicker measure needs what lies inside.
- **The name of a view never changes its meaning** (stage 3). A better one gets a new name ("Orrastra 2"), so an old scene keeps its look.
- **New scenes begin with our own view, *Orrastra*** (stage 3), and name it in the file. In blind pairs (December 31, 2026) the owner took it over AgX twice and over ACES 2.0 once, and saw no difference from *Standard* at night. One look each, so this can still change: it is one line in `scene/src/empty.orrastra`.
- **A scene that says nothing about its colors means *Standard*** (stage 3), for good.
- **Views come as tables made here, without the OpenColorIO library** (stage 3). ACES 2.0 is a file made with it once. A studio's own config would need the library, and is not built.
- **AgX and ACES 2.0 stay at ordinary white on an HDR screen** (stage 3). There are other forms of them for bright screens, but those look different, and a scene would change with the screen it is on.
- **A person's keys win over those of a new version** (stage 2). A key that a new tool brings and the person has given away is left out, and the tool has no key until they choose one.
- **Two tools never share a key in one place** (stage 2). The page names the other one and offers to swap.
- **Preferences are written at once** (stage 2), with no Save. Resetting everything asks and keeps a copy.
- **Alt and a letter opens no menu** (stage 2): in Blender those are keys of tools (Alt+G, Alt+H). F10 opens the menus, and letters look for a line in the one that is open.
- **Big geometry is drawn from a tree of plainer and plainer patches** (stage 2, piece 21), with a hem at their edges. The other way, groups of triangles that share their borders (Nanite), has no hems, but it needs all of a geometry at
  once to be made, and its order hangs on every triangle. A tree over space is made from a few patches at a time, so a geometry may be larger than the memory. The picture engine may choose anew: it asks for patches and doesn't care how they came to be.
- **Meshes are made plainer by `meshopt`** (stage 2; MIT). It keeps normals in mind, is quick, and is used everywhere.
- **The card's memory for shapes is a limit, not a wish** (stage 2): less detail, never a crash. What could be drawn with more memory is said in Memory and Disk, not over the picture.
- **What a simulation made is kept until the person deletes it** (stage 2), because a night's work is no cache. Only the frames of a scene that was never saved go, with its closed session.
- **A simulation that is stopped stays stopped** (stage 2) until the person simulates again or opens another scene. It would begin anew at every change otherwise.
- **Playing waits at the first frame that is not simulated yet** (stage 2), so nothing is shown that didn't happen. When simulating is stopped or has failed it plays on past it.
- **Frames made by an older version of the code still play, and say so** (stage 2). They are made anew only when somebody asks, or when the simulation has to go on past them.
- **A bake keeps its own frames, whatever changes** (stage 2), and *Free Bake* deletes nothing, so undo brings it back.
- **A scene packed into one file goes without its simulated frames** (stage 2), baked ones too, and packing says so. They can be many times the size of the rest.
- **A camera is an object that shows a camera node** (stage 3). The object says where it hangs, the nodes what it sees. The one marked *in use*, and the cuts
  on the timeline, say which camera a frame is seen through (`nodes::camera::in_use`).
- **A light is an object that shows a light node** (stage 3, piece 9), one node type for all four types of light, so a light changes its type and keeps its place, its name and its values. Not a list beside the objects, as the old app had.
- **A scene without a light stands in one sun** (stage 3, piece 9), so nobody begins in the dark. The first light of its own, even a hidden one, takes that sun away: whoever lights a scene wants to see that light alone.
- **The view draws every lens straight** (stage 3) and says so where the camera's lens bends. The picture engine draws them all. It ends when the view is the engine (piece 4).
- **Points, edges and faces are handles on a solid that stays a field** (stage 4). The owner agreed to six choices about pulling them (December 31, 2026, from pictures and words; to be felt again in the first build): a face that is no longer flat
  folds, outward when pulled out and inward when pushed in; a plain drag on a corner sizes the box, and only with a key held that corner moves alone; a pocket cut earlier rides on its face and keeps its shape; bevels keep their width; a round rim shows no points
  until one is added; pulled through itself is allowed and marked red. The key for giving is *G*, and *F* turns the fold (piece 7; to be felt in the build too).
- **What a shape says of its parts wins for the weight, and an object's material for the look** (stage 3, piece 5). In the old app a look was only how a thing looks, and *Physical Material* said what its parts are made of, so old scenes keep both. Somebody who gives a thing gold sees gold; a rubber grip in it still weighs as rubber, and the panel says so.
- **What stage 4's hands do, by the owner's word** (December 31, 2026; built by its pieces, [STAGE4.md](STAGE4.md)). A wall thinner than the bevel beside it stays, and the bevel gets smaller there: a seam goes by the edge two faces make, not by nearness (*Seams*; bevels on picked edges do; the seam of a cut still takes a wall under 0.6 of its size, until a rule is found that is as quick). Points, edges and faces light up only with *Shape* on, so a plain drag moves the object. Claws, swords and maces only carve in stage 4; real damage comes with the solvers in stage 5. The panel's race is run against a published recording.
- **What people make on the card is data, read by fixed programs** (stage 3, piece 5). Slang does not ship to make programs of materials. Measured on an RTX 4090 with 200 different materials mixed: as quick as
  with programs made for them. A new material never waits.

- **Placing the 3D cursor or the work plane is an undo step** (stage 4, piece 2), one for each press however far it is dragged, as both are in the scene. The pivot of the moment is not in the scene and no step: it goes when something else is picked or another pivot is chosen, and doesn't come back.
- **A size goes along an object's own axes** (stage 4, piece 2) unless other axes are chosen by name. Along those an object that is turned gets a slant, which it can hold. **The places** of several objects sized about one point go along the chosen axes: with *Global* the world's, with *Local* each object's own.
- **What follows a part keeps its last place in the file** (stage 4, piece 8). So a scene opens and is drawn without working out any shape, a script can read where things stand, and nothing falls to the floor when the part is gone. The price: whatever changes a shape must go through a
  command, which looks at the followers after it.
- **Videos are made by FFmpeg 9.1 with x264, in five codecs** (stage 3, piece 23). *H.264* is the small file, as it plays everywhere, on phones and in browsers too. *ProRes 422 HQ* and *DNxHR HQX* are for an edit: DaVinci Resolve reads both on Windows and Linux. *ProRes 4444* keeps what is see-through, and *FFV1* every bit.
  - **Licences:** FFmpeg is LGPL or GPL, x264 is GPL-2.0-or-later; built together they are GPL-3.0-or-later as we are, and cost nothing. Both go beside the program with their licences and the address of their source.
  - **Patents:** for H.264 [Via LA](https://via-la.com/wp-content/uploads/2025/09/avcweb.pdf) asks nothing for the first 100,000 programs a year; above that somebody has to look at it again. The format of ProRes is public (SMPTE RDD 36), but Apple lists the programs it has authorized, and ours is not among them. DNxHR is SMPTE's VC-3.
  - **Left out:** H.265, for its patents. AV1, because its best free encoder (SVT-AV1) has a licence that `about.toml` doesn't name (BSD-3-Clause-Clear), which is the owner's to add. Encoders written in Rust are young, and none has all of these. An old scene that asks for H.265, AV1 or VP9 gets H.264.

## Open

- **A window beside the main one has a card of its own** (stage 2, piece 19): `Painter` stays as it is, and one stuck window holds up no other. The price: shapes and letters are on the card twice when two windows
  show them, and each window gets its even part of the limit. The other way is one painter for all windows.

- **Is a shape drawn straight from its recipe?** (stage 1, cutting test). So far yes. A recipe is an ordered list of solids joined on or cut out. When it changes,
  the card sorts the steps into cells, so a ray asks only the few steps near it. A thin groove or a small bevel is drawn exactly at any zoom, and moving an old cut
  costs about the same as drawing a new one. While the view stands still, only the pixels a change can touch are drawn again. While things move, one pixel in four
  looks for shadows. Measured on an RTX 4090 (December 30, 2026, one part, one ray a pixel, off screen): all 114 cases keep up with the hand, at 2560 x 1440 and at
  3840 x 2160. The hardest, turning the view close up on 50 crowded cuts at 3840 x 2160, trails 21 to 23 ms behind the hand, where 25 is the limit, so there is
  little to spare. Not settled: slower cards; one picture is one piece of work for the card and doesn't always fit 4 ms slices (up to 10 ms); many such parts in one
  picture; cuts into shapes that are not recipes. The picture engine takes any number of steps (stage 3, piece 3).
- **The view's work for the card** (stage 1, before big scenes). It is one piece a picture, up to about 12 ms on a fast card. New shapes are sorted
  over several pictures and missing until then. 4 ms slices need smaller pieces. At most 16 MB go to the card for one picture.
- **Programs for the card are made when the window opens** (those of X-ray when it is first on), side by side, while the thread that draws waits. Finished ones are kept in a file of our own (`gpu/src/kept.rs`), as the driver's own store is shared by every program on the PC and stores nothing new when it is full: then each start took a second longer. The file counts only for the same card, driver and build of Orrastra, and only when it is whole. Drivers trust it, so it lies in the person's own folder, as the driver's does. Jobs come when there are enough programs to wait for.
- **The picture engine and the window on one card** (stage 3, piece 1). Both send to one queue, each work under a few milliseconds. A second queue was not tried: no driver promises that two run side by side. Two windows can show pictures of one `Renderer` only on the same card object, and each window has one of its own, so piece 4 settles this.
- **Whether a node that a person stopped starts again by itself** (stage 2). Now it does at the next change anywhere in the scene, like one that a full disk stopped. It could wait until
  something it hangs on changes, or until it is asked for. For the owner to feel in the build.
- **Assets in files of their own** (stage 4): today a scene holds the assets it uses, and copying a node takes its asset along.
