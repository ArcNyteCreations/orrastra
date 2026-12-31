#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Gathers the licences of everything inside the Windows programs into the folder licences. One that about.toml does not allow
# stops it.
set -euo pipefail
cargo about --version 2>/dev/null | grep -q 0.9.3 || cargo install cargo-about --version 0.9.3 --locked --features cli
mkdir -p licences
for part in app mcp cutting; do
  cargo about generate --locked --fail --target x86_64-pc-windows-msvc --manifest-path crates/$part/Cargo.toml ci/licences.hbs -o licences/$part.txt
done
