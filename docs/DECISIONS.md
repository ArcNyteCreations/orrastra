# Decisions

What is settled in the code and why, newest last, and what is still open. Change an entry when it stops being true.

## Settled

- **Vulkan through `ash`, version 1.3** (stage 0). The plan wants one Vulkan device for the window and the 3D view, and Slang makes
  Vulkan programs. `ash` is a thin, complete binding and hides nothing we will need, such as ray tracing.
- **`Card` is made to be shared, `Screen` is for windows that leave the drawing to us** (stage 0). Any thread may use the `Card`; it lets one at a
  time at the queue. `Screen` takes a window's raw handles and makes its own surface and swapchain, which suits winit and a toolkit of our own.
- **A thread of its own draws** (stage 1). The window's thread hands `Painter` what to draw and never waits for the card or the screen.
- **Slang is compiled when Orrastra is built** (stage 1), by Slang's own release, pinned by checksum. So no one waits for it and it doesn't ship. The
  drivers' own step from SPIR-V to the card remains, and is not measured on a real card yet.
- **All programs share one layout, buffers are reached by address, images by number** (stage 1). No code to connect each program, and the same
  way in for every part of the app. It needs features every desktop card with Vulkan 1.3 has.
- **All images stay in Vulkan's GENERAL layout** (stage 1). Simpler by far; what it costs on a real card is to be measured with the picture engine.
- **Lavapipe (Mesa) is the software driver for tests** (stage 0). It has all of Vulkan 1.3 and ray queries, and the old app
  tested on it too. It proves correct results, never speed.
- **Two automatic jobs** (stage 0). Windows builds the real program, opens its window and looks at the screen. Linux runs the style
  and warning checks and Vulkan's own checker.
- **Licences are read from the parts themselves** (stage 0). `cargo-about` writes the list that ships with each build, and stops the
  build at a licence not in `about.toml`.

## Open

- **The window toolkit** (stage 1): our own or Qt Quick, by contest. Today's window is opened by `winit`, only in
  `crates/app/src/main.rs`, and holds no panels, text or widgets on purpose. It must not count as a head start.
  Sharing the `Card` with Qt Quick is untested and part of the contest. Known so far: Qt makes the swapchain itself, so `Screen` would go unused and
  the 3D view would be handed over as a texture; it needs our raw device and may need its own extensions, which `Card::open` doesn't
  take yet; and its thread would use the queue without our lock, so our work needs a second queue or has to go through Qt's thread.
- **A lost graphics card** (stage 2, with the scene). Today any graphics error closes the program. `vk::Result` is kept inside each error,
  and everything can be made again from a new `Card`; what is missing is the code that does it, and keeps the scene.
- **How "the same" is judged against the old app's answers** (stage 2 for data and nodes, stage 3 for pictures).
