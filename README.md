# Orrastra

A free, open 3D film tool: modeling, materials, animation, simulation and final renders in one app.

This is Orrastra built again from the ground up, in Rust, with Slang on the graphics card. **It is at the very
start: so far you can add, move, cut and join simple shapes, wire nodes, write scripts and add-ons ([how](docs/ADDONS.md)), let an AI program help (Script > AI), open and save.** The app people can use today is the old one,
[orrun-fx](https://github.com/ArcNyteCreations/orrun-fx).

## Try the newest build

Open the latest run of [build on main](https://github.com/ArcNyteCreations/orrastra/actions/workflows/build.yml?query=branch%3Amain), download
`orrastra-windows` at the bottom of the page (you need to be signed in to GitHub), unpack it and start
`orrastra.exe`. It needs Windows 10 or newer and a graphics card driver with Vulkan 1.3. The build is not signed
yet, so Windows may ask whether to run it: More info, then Run anyway.

## Build it yourself

Install [Rust](https://rustup.rs), then `cargo run --release`. [CLAUDE.md](CLAUDE.md) says how the code is laid out
and how we work; [docs/REVIEW.md](docs/REVIEW.md) is what every change is checked against.

## Licence

[GPL-3.0-or-later](LICENSE).
