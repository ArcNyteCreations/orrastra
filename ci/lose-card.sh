#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Runs the debug program under Vulkan's checker and loses its graphics card on purpose (ORRASTRA_LOSE_CARD, crates/app/src/lost.rs).
# Lost twice, it has to go on and show the same window. Lost three times, it has to close, and offer the scene at the next start. Needs what
# see-window.sh needs, and xwd:
#     xvfb-run -a -s "-screen 0 1600x1000x24" ci/lose-card.sh target/debug/orrastra
set -euo pipefail
export ORRASTRA_NEED_CHECKER=1
work=$(mktemp -d)
export HOME=$work
ready=$work/ready
openbox --startup "touch $ready" & manager=$!
trap 'kill ${app:-} $manager 2>/dev/null || true; rm -rf "$work"' EXIT
timeout 30 sh -c "until [ -e $ready ]; do sleep 0.05; done"

# Opens the program and puts a cube in the scene, which nobody saves.
start() {
    ORRASTRA_LOSE_CARD="$1" "$program" "${@:2}" 2> "$work/said" & app=$!
    window=$(timeout 30 xdotool search --sync --onlyvisible --name 'Orrastra' | head -1)
    xdotool windowactivate --sync "$window" windowsize --sync "$window" 900 600
    # The star in the title says that the cube is in the scene. Without one after 10 seconds it is typed again, as the keys may have come
    # before the window was ready for them. (44 starts, up to 24 side by side, never lost one; only GitHub's machines failed here.)
    for _ in 1 2 3 4; do
        sleep 0.5
        xdotool key Escape; xdotool key F3; sleep 0.3; xdotool type cube; sleep 0.3; xdotool key Return
        xdotool mousemove 5 5
        for _ in $(seq 40); do
            case "$(xdotool getwindowname "$window")" in \**) return ;; esac
            sleep 0.25
        done
        echo "no cube in the scene yet, so it is typed again"
    done
    echo "the cube never came into the scene"
    exit 1
}

# The window's pixels, as a sum. But for the bar at the bottom: it says what is held of memory, and that never rests.
seen() {
    xwd -silent -id "$window" -out "$work/seen"
    head -c -$((900 * 40 * 4)) "$work/seen" | tail -c $((900 * 560 * 4)) | md5sum
}

# Whether the cube is on the screen: 50 pixels in a row on its front are all light. One is not enough: a letter of the search is light too.
cube() {
    seen > /dev/null
    from=$(($(stat -c %s "$work/seen") - 900 * 600 * 4 + (300 * 900 + 280) * 4))
    od -An -v -tu1 -w4 -j $from -N 200 "$work/seen" | awk '$1 < 120 { dark = 1 } END { exit dark || NR != 50 }'
}

# Waits for it. A busy machine shows the cube seconds after it is in the scene, and in the title. A picture from before that is no measure.
comes() {
    for _ in $(seq 240); do if cube; then return; fi; sleep 0.25; done
    echo "the cube is in the scene, but not on the screen after a minute"
    exit 1
}

# Whether the program does next to nothing for 2 seconds. A picture that stays the same is not enough: it may be a rough one that waits for
# the next one's programs.
idle() {
    used() { awk '{ print $14 + $15 }' "/proc/$app/stat"; } # in hundredths of a second
    local from
    from=$(used)
    sleep 2
    [ $(($(used) - from)) -lt 20 ]
}

# Where the window is not as it was at rest, for whoever has to find out why.
differs() {
    { cmp -l "$work/rest" "$work/seen" || true; } | awk -v from=$(($(stat -c %s "$work/seen") - 900 * 600 * 4)) '
        { p = int(($1 - 1 - from) / 4); x = p % 900; y = int(p / 900) }
        p < 0 || y >= 560 { next }
        !n++ { left = right = x; top = y }
        { if (x < left) left = x; if (x > right) right = x; bottom = y }
        END { if (n) print n " bytes differ, from " left "," top " to " right "," bottom; else print "it is the same now" }'
}

# Waits until it looks like that.
same() {
    for _ in $(seq 240); do
        if [ "$(seen)" = "$1" ]; then return; fi
        sleep 0.25
    done
    echo "$2"
    differs
    exit 1
}

program=$1
mkdir "$work/scenes"
shot=$work/scenes/shot.orrastra
cp "$(dirname "$0")/../crates/scene/src/empty.orrastra" "$shot"
cp "$shot" "$work/before"
start "$work/now 2" "$shot"
comes
before=
until [ "$(seen)" = "$before" ] && idle; do before=$(seen); done
cp "$work/seen" "$work/rest"
[ ! -s "$work/said" ] || { cat "$work/said"; exit 1; }
# Only now: a slow machine takes half a minute to draw the resting view as smooth as it gets.
touch "$work/now"
timeout 30 sh -c "until [ \$(wc -l < $work/said) = 2 ]; do sleep 0.1; done"
told= # it says what happened, for 3 seconds
for _ in $(seq 150); do if [ "$(seen)" != "$before" ]; then told=1; break; fi; sleep 0.1; done
[ "$told" ] || { echo "the person was not told"; exit 1; }
same "$before" "the window is not the same after the card was lost"
xdotool windowsize --sync "$window" 1000 700 # a window that only keeps its last picture would not follow
sleep 1
xdotool windowsize --sync "$window" 900 600
same "$before" "the window no longer follows its size"
kill $app
wait $app || true
cat "$work/said"
[ "$(cat "$work/said")" = "$(printf 'the graphics card is lost on purpose\n%.0s' 1 2)" ] # and nothing from the checker

export ORRASTRA_HOME=$work/second # the first one was killed, so its work would be offered now
start "$work/again 3 3" "$shot"
comes # a card that is lost before leaves nothing to keep
touch "$work/again"
for _ in $(seq 300); do kill -0 $app 2>/dev/null || break; sleep 0.2; done
if kill -0 $app 2>/dev/null; then cat "$work/said"; echo "it did not close after the third loss"; exit 1; fi
if wait $app; then echo "it closed as if nothing was wrong"; exit 1; fi
cat "$work/said"
grep -q "three times within a minute" "$work/said"
grep -q "Your work is safe" "$work/said"
grep -q field_box "$ORRASTRA_HOME"/local/sessions/*/journal-*
[ ! -e "$ORRASTRA_HOME"/local/sessions/*/closed ]
cmp "$shot" "$work/before" # the person's own file is as they saved it
echo "went on after two losses, and kept the scene after the third"
