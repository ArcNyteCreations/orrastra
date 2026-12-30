# Decisions

What is settled in the code and why, newest last, and what is still open. Change an entry when it stops being true.

## Settled

- **Vulkan through `ash`, version 1.3** (stage 0). The plan wants one Vulkan device for the window and the 3D view, and Slang makes
  Vulkan programs. `ash` is a thin, complete binding and hides nothing we will need, such as ray tracing.
- **`Card` is made to be shared, `Screen` is for windows that leave the drawing to us** (stage 0). Any thread may use the `Card`; it lets one at a
  time at the queue. `Screen` takes a window's raw handles and makes its own surface and swapchain, which suits winit and a toolkit of our own.
- **A thread of its own draws** (stage 1). The window's thread hands `Painter` what to draw and never waits for the card or the screen.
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
- **Two automatic jobs** (stage 0). Windows builds the real program, opens its window and looks at the screen. Linux runs the style
  and warning checks and Vulkan's own checker.
- **A press, a key and a letter are each answered where the mouse was at that moment** (stage 1), also when many come before the next
  picture (`app/src/hands.rs`). On a slow card a click would otherwise land where the mouse is by now.
- **The Windows clipboard is our own few lines** (stage 1): the usual crate brings a licence that is not in `about.toml`.
- **Licences are read from the parts themselves** (stage 0). `cargo-about` writes the list that ships with each build, and stops the
  build at a licence not in `about.toml`.

## Open

- **Is a shape drawn straight from its recipe?** (stage 1, cutting test). So far yes. A recipe is an ordered list of solids joined on or cut out. When it changes,
  the card sorts the steps into cells, so a ray asks only the few steps near it. A thin groove or a small bevel is drawn exactly at any zoom, and moving an old cut
  costs about the same as drawing a new one. Measured on an RTX 4090 (December 30, 2026, one part, one ray a pixel, off screen): 50 of 54 cases keep up with the
  hand, among them every one at 2560 x 1440. The other four are 50 cuts seen close up at 3840 x 2160: 60 pictures a second still, but the cut trails 26 to 36 ms behind the
  hand, where 25 is the limit. The first thing to try there is cheaper shadows while the hand moves. Not settled: one picture is one piece of work for the card and
  doesn't always fit 4 ms slices (up to 17 ms); many such parts in one picture; more than 128 steps; cuts into shapes that are not recipes. The cutting test's ring,
  strip and letters don't count in the contest below.
- **What a bevel does to a thin wall** (stage 4, with the owner). A seam acts wherever two surfaces are near each other, not only at the edge they make. So a wall between two
  cuts goes away over its whole height when it is thinner than the later cut's bevel (0.6 of its size when round). Ways out: hold the seam back by the
  thickness of what is between, or let it count only where the two surfaces meet at an angle.
- **The window toolkit** (stage 1): our own or Qt Quick, by contest. Ours is `crates/ui`, `window` and `app`; if Qt wins, those three go.
  Qt's is `crates/app-qt`, with `ci/qt` and `qt.yml`; if ours wins, those go. Qt and our 3D view share one `Card`, and Vulkan's checker finds nothing wrong: Qt's
  drawing thread gives the queue all its work, ours too. **The price of Qt:** work for the card from any other thread (simulations, renders, reading pictures back) needs a
  queue of its own. Qt also uses the queue outside its pictures, as when the window changes size, and nobody can keep it off. Most cards have several
  queues; where there is one, such work has to pass through Qt's drawing thread. Until then work from another thread is refused (`Card::only_here`).
  Qt's thread would also make the window wait for a slow card; `app-qt/src/window.cpp` holds the next picture back instead. While a window changes size Qt waits all the same,
  for one picture at a time; ours doesn't. The Windows build with Qt adds about 95 MB of DLLs, and needs Microsoft's C++ runtime on the PC.
- **The view's work for the card** (stage 1, before big scenes). It is one piece a picture, and the first picture after a scene opens also sends and sorts every shape.
  The 4 ms slices need a few shapes sorted a picture, the others drawn as boxes until then. The memory for shapes only grows, and is filled anew when it is full.
- **Programs for the card are made when the window opens**, by the thread that draws, and not kept on disk. Jobs and a cache come when there are enough to wait for.
- **What people make on the card** (materials from nodes, formulas, shape recipes): run as data by fixed programs, or does Slang ship and make programs of them? The first
  never waits, the second draws faster. Decided with the picture engine, measured. Until then: as data.
- **Limits for scripts** (before AI writes scripts): none yet on memory, on the length of a printed line and on how much a script may ask for. On Windows a memory
  limit goes into the job object that already ends the process with the app (`family.rs`).
- **What of `gpu` stays** (end of stage 1): whatever neither the window nor the cutting test uses by then goes.
- **A lost graphics card** (stage 2, with the scene). Today any graphics error closes the program. `vk::Result` is kept inside each error,
  and everything can be made again from a new `Card`; what is missing is the code that does it, and keeps the scene.
- **How "the same" is judged against the old app's answers** (stage 2 for data and nodes, stage 3 for pictures).
