#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Puts the FFmpeg that the job "encoder" of this run made, or kept from before, into the folder ffmpeg: get-ffmpeg.sh windows|linux
# Most often it is there already. After a change of ci/ffmpeg.sh it takes a few minutes, and the other jobs don't wait to begin.
set -euo pipefail
until=$((SECONDS + 600))
until gh run download "$GITHUB_RUN_ID" --repo "$GITHUB_REPOSITORY" --name encoder --dir encoder 2> why.txt; do
    if [ $SECONDS -gt $until ]; then
        cat why.txt
        echo "FFmpeg never came. See the job \"encoder\""
        exit 1
    fi
    sleep 5
done
rm why.txt
mv "encoder/$1" ffmpeg
rm -r encoder
chmod +x ffmpeg/ffmpeg* # an artifact forgets it
