#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Puts the programs for the card that the two jobs "shaders" of this run made, or kept from before, into target/shaders. The job "windows" is
# the longest one, so it begins without waiting for those. Should they not come, the build makes them itself.
set -euo pipefail
until=$((SECONDS + 420))  # making them takes longer than waiting, by minutes
mkdir -p target/shaders
# Cargo marks the folder only when it makes it, and crates/slang knows it by the mark
[ -f target/CACHEDIR.TAG ] || echo "Signature: 8a477f597d28d172789f06886806bc55" > target/CACHEDIR.TAG
for half in 1 2; do
    until gh run download "$GITHUB_RUN_ID" --repo "$GITHUB_REPOSITORY" --name "shaders-$half-$NAME" --dir made-shaders 2> why.txt; do
        if [ $SECONDS -gt $until ]; then
            cat why.txt
            echo "They did not come. See the job \"shaders ($half)\""
            rm why.txt
            exit 0
        fi
        sleep 5
    done
    mv made-shaders/* target/shaders/
    rmdir made-shaders
done
rm why.txt
