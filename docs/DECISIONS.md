# Decisions

What is settled in the code and why, newest last, and what is still open. Change an entry when it stops being true.

## Settled

- **Vulkan through `ash`, version 1.3** (stage 0). The plan wants one Vulkan device for the window and the 3D view, and Slang makes
  Vulkan programs. `ash` is a thin, complete binding and hides nothing we will need, such as ray tracing.
- **`crates/gpu` takes any window's raw handles** (stage 0). So the same drawing code serves whichever window toolkit wins.
- **Lavapipe (Mesa) is the software driver for tests** (stage 0). It has all of Vulkan 1.3 and ray queries, and the old app
  tested on it too. It proves correct results, never speed.
- **Two automatic jobs** (stage 0). Windows builds the real program, opens its window and looks at the screen. Linux runs the style
  and warning checks and Vulkan's own checker.
- **Licences are read from the parts themselves** (stage 0). `cargo-about` writes the list that ships with each build, and stops the
  build at a licence not in `about.toml`.

## Open

- **The window toolkit** (stage 1): our own or Qt Quick, by contest. Today's window is opened by `winit`, only in
  `crates/app/src/main.rs`, and holds no panels, text or widgets on purpose. It is not a head start for either.
- **How Slang is driven from Rust** (stage 1). Nothing uses a graphics card program yet: the first drawing only fills boxes.
- **How "the same" is judged against the old app's answers** (stage 2 for data and nodes, stage 3 for pictures).
