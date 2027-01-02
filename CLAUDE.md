# Working on Orrastra

For everyone who changes this repo, person or AI session. Keep this file short: a rule goes in when breaking it has
cost something, and out when it no longer applies.

## Before you start

- The approved plan is `orrastra/ROADMAP.md` in the project's shared files (`/mnt/project-files/` in a project
  thread). It says which stage we are in and what "done" means. Its rules (section 1) hold everywhere. Don't start a
  later stage.
- [docs/STAGE2.md](docs/STAGE2.md): the design and the pieces of the stage we are in, each with how it is checked.
- [docs/STAGE3.md](docs/STAGE3.md): the design and the pieces of the next stage, the picture engine. Nothing of it is built before the
  foundation's clean-up pass is merged, except its tests on the owner's PC (piece 0).
- [docs/STAGE4.md](docs/STAGE4.md): the same for the stage after, making things by hand. Its pieces wait for the parts of stage 3 they name, except its tests.
- [docs/STAGE5.md](docs/STAGE5.md): the same for things that move. Nothing of it is built before stage 4 is done, except its tests. Whoever writes a piece of stage 3 or 4 reads its table *What stages 3 and 4 must still leave room for*.
- [docs/DECISIONS.md](docs/DECISIONS.md): what is settled in the code, and what is still open. Don't settle an open one
  by accident.
- The old app, [orrun-fx](https://github.com/ArcNyteCreations/orrun-fx), is for reading only: no fixes, branches or issues
  there. Notes on how it works are in the shared files, `orrastra/old-app-detail/00-START-HERE.md`. Bring over what it
  does, not how it is built.

## Never in this repo

It is public, and so are its build logs and downloads. Film scenes, characters bought or scanned, face scans, story and
character names, and pictures of any of them never go in: not in code, tests, commit messages, pull requests or
build files. Test scenes are made for testing. When unsure, leave it out and ask.

## The code

| Where | What |
| --- | --- |
| `crates/app` | The program, `orrastra.exe` |
| `crates/gpu` | The graphics card: one Vulkan device for the window and the 3D view. Knows no window toolkit |
| `crates/scene` | A scene and its files. Nothing in a file is ever lost |
| `crates/color` | From light to the colors of a screen: views, exposure, HDR. Knows no card and no scene |
| `crates/jobs` | The workers: long work beside the window |
| `crates/store` | Data in blocks, in memory or on disk |
| `crates/geometry` | Points, faces and curves as columns, and formulas over them |
| `crates/levels` | Geometry in levels of detail, for the view |
| `crates/exchange` | Model files of other programs, read piece by piece. Knows no scene and no nodes |
| `crates/nodes` | What each type of node does, and the engine that works out what is wanted. A new type: `NodeCode` here, its answers in `tests` |
| `crates/core` | The one list of tools, undo, Python, what the panels read. Knows no toolkit and no graphics card |
| `crates/tools` | The frame around every tool: a tool is data around a command (`TOOLS`). Knows no window |
| `crates/strokes` | Brushes, strokes and the dabs that come of a hand, for sculpting, paint and hair. Knows no shape, no window and no card |
| `crates/paint` | What strokes of paint leave on a surface, in tiles that can be made again. Knows no recipe, no window and no card |
| `crates/sculpt` | What a brush does to a shape: tiles of distances over the recipe. Knows no nodes, no window and no card |
| `crates/mcp` | What stands between an AI and the app: the program AI programs start, and the walled-in Python for their scripts |
| `crates/view` | The 3D view, drawn into an image. Knows no toolkit |
| `crates/render` | The picture engine: paths of light on the card, on a thread of its own. `judge` compares pictures by numbers and makes blind pairs (`orrastra-judge`). Knows no scene files and no toolkit |
| `crates/denoise` | Takes the grain out of a finished picture, on the card: Open Image Denoise's network in programs of our own. Knows no renderer |
| `crates/output` | The processes that render a scene into files, and those files: EXR, PNG, TIFF, JPEG |
| `crates/ui` | Our own toolkit: text, fields, menus, icons. Knows nothing of scenes |
| `crates/window` | Everything inside our window. Tests use it without a screen (`tests/stage`) |
| `assets` | Fonts and icons, with their licences |
| `crates/slang` | For build scripts: turns `.slang` files into programs for the card |
| `crates/field` | Shapes as a recipe of solids and cuts, worked out in Rust and on the card. Knows no window |
| `docs/DESIGN.md` | How the parts fit together |
| `docs/ADDONS.md` | For people who write scripts and add-ons |
| `docs/WORDS.md` | What the names in the code mean, and the rules for a new name |
| `tests/old-app` | What the old app answers, to check ours against. Its README says how to use it |
| `ci` | Scripts of the automatic build |

- Add a crate when a part has a real edge, not in advance.
- Only code that is used. What gets replaced goes in the same change, with its tests.
- `unsafe` only at the edge to Vulkan, Windows or a C library, each with a `// SAFETY:` line saying why it holds.
- Errors reach the person in plain words, with what to do. `unwrap` is for tests.
- The window thread draws and takes input, nothing else: no files, no long work, and no wait
  without a short limit.
- Outside code must be free and fit for GPL-3.0-or-later (`about.toml`; the build refuses the rest). Pin what is
  downloaded by its checksum.
- Words on screen, in docs and in comments are plain and short. Use Blender's names for things Blender has.
- Names in code follow [docs/WORDS.md](docs/WORDS.md): one word, one meaning. Search before you add a public name.

## Tests

A test must protect something that matters: correct results, saved scenes, crashes, speed, or a bug that really
happened. Test what a person sees or gets, not how the code does it. One good test beats ten small ones; if it could
only fail when someone rewrites the code, leave it out.

```
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
cargo fmt
```

Builds go quicker so (4 cores, measured Dec 31):

- In a fresh cloud machine, before the first build: `/mnt/project-files/orrastra/ready-builds/ready-builds.sh take`. The outside code is then
  built already.
- One set of tests: `cargo test --workspace --test window`, not `-p orrastra-window --test window`. With `-p`, outside code gets other
  features and is built a second time: 76 seconds the first time, instead of 3.
- Leave `CARGO_INCREMENTAL` and the debug settings alone. Without the first, a small change in `crates/scene` takes 96 seconds instead of 36, and
  changing the second builds everything anew.

Tests need a Vulkan driver. Without a graphics card, Mesa's software driver does it. On Linux:
`apt-get install libfontconfig-dev mesa-vulkan-drivers vulkan-validationlayers` (the last is Vulkan's own checker; debug builds and tests use
it when it is there, and a mistake it finds fails the test). On GitHub's Windows machines `ci/software-vulkan.ps1` sets it up.
The picture tests go quicker with `GALLIVM_PERF=nopt`; on Linux say `ulimit -s 65536` first, or the driver may run out of stack.
To try the window without a screen: `ci/see-window.sh`.

A ready pull request leaves out the Linux tests that Windows runs too; drafts and main run them. A test that only Linux runs goes into the
filter of `linux only` in `build.yml`, or a ready pull request does not run it.

**All checks on GitHub together take 15 minutes at most, waiting for a machine included.** They run side by side, so when one nears 9 minutes, split it into two jobs in
`.github/workflows/build.yml`. Making a slow test quicker comes first; leaving one out to save time doesn't count.

## Pull requests

- One per finished feature, small fixes included. As many side by side as there are truly separate parts: one
  writer for each part of the code. In stage 2, [docs/STAGE2.md](docs/STAGE2.md) says who has which.
- Run the three commands above, then push once. Don't merge `main` into a branch just to catch up.
- Keep a pull request a draft while you still push: a draft is checked without the tests on Windows, in less machine time. Mark it
  as ready when you think it is done. Then all checks run, and only such a run counts for a merge.
- **Nothing merges itself.** The author never merges. Fresh sessions review against [docs/REVIEW.md](docs/REVIEW.md), which
  says who merges and when. Answer every finding on the pull request.
- Say in the pull request what a person can now do, how it was checked, and what is not done. Say which parts need the second
  review.
- A stage is finished when the owner has tried the build and says so. After each stage new features stop for one clean-up pass.

## Handing over

At the end of a piece of work, write what the next session needs into the project's memory: what is done, what is open, what
surprised you. Not what the code already says.
