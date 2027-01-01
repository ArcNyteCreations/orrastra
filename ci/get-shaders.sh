#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Puts the programs for the card that the job "shaders" of this run made, or kept from before, into target/shaders. The job "windows" is
# the longest one, so it begins without waiting for that job. Should they not come, the build makes them itself.
set -euo pipefail
until=$((SECONDS + 180))
until gh run download "$GITHUB_RUN_ID" --repo "$GITHUB_REPOSITORY" --name shaders --dir made-shaders 2> why.txt; do
    if [ $SECONDS -gt $until ]; then
        cat why.txt
        echo "They did not come. See the job \"shaders\""
        rm why.txt
        exit 0
    fi
    sleep 5
done
rm why.txt
mkdir -p target/shaders
# Cargo marks the folder only when it makes it, and crates/slang knows it by the mark
[ -f target/CACHEDIR.TAG ] || echo "Signature: 8a477f597d28d172789f06886806bc55" > target/CACHEDIR.TAG
mv made-shaders/* target/shaders/
rmdir made-shaders
