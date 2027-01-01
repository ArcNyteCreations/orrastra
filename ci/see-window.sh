#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Runs the debug program under Vulkan's checker while its window is resized, hidden and closed, and Orrastra's while a second
# one is beside it. The program fails by itself when the checker found a mistake. Needs xvfb, openbox, xdotool, wmctrl and a
# Vulkan driver:
#     xvfb-run -a -s "-screen 0 1600x1000x24" ci/see-window.sh target/debug/orrastra
# With ORRASTRA_PLAIN_WINDOW set, the same without VK_EXT_swapchain_maintenance1, which not every driver has.
set -euo pipefail
export ORRASTRA_NEED_CHECKER=1
ORRASTRA_HOME=$(mktemp -d) # the panels of whoever tries this stay as they are
export ORRASTRA_HOME
# A window that opens while openbox still starts is never shown, and openbox names itself (wmctrl -m) before it is ready.
ready=$(mktemp -u)
openbox --startup "touch $ready" & manager=$!
timeout 30 sh -c "until [ -e $ready ]; do sleep 0.05; done"
rm "$ready"
"$1" & app=$!
trap 'kill $app $manager 2>/dev/null || true; rm -rf "$ORRASTRA_HOME"' EXIT
window=$(timeout 30 xdotool search --sync --onlyvisible --name 'Orrastra' | head -1)
RANDOM=1
for _ in $(seq 60); do
    xdotool windowsize "$window" $((RANDOM % 1500 + 1)) $((RANDOM % 900 + 1))
    sleep 0.03
done
xdotool windowminimize "$window"
sleep 0.5
xdotool windowactivate --sync "$window" windowsize "$window" 900 600
sleep 1
xdotool mousemove --window "$window" 300 300 key F3
sleep 0.5
xdotool type "copy to new window"
sleep 0.5
xdotool key Return
other="3D View - Orrastra"
second=$(timeout 30 xdotool search --sync --onlyvisible --name "$other" | head -1)
for size in 900 300 700; do xdotool windowsize "$second" $size $size; sleep 0.3; done
wmctrl -c "$other"
for _ in $(seq 50); do wmctrl -l | grep -q "$other" || break; sleep 0.2; done
if wmctrl -l | grep "$other"; then echo "the second window did not close"; exit 1; fi
wmctrl -c "Orrastra"
# It closes once the driver has made the program of the view it was at. Without a card and its cache that takes up to 20 seconds.
for _ in $(seq 300); do kill -0 $app 2>/dev/null || break; sleep 0.2; done
if kill -0 $app 2>/dev/null; then echo "it did not close"; exit 1; fi
wait $app  # its own exit code
echo "opened, followed 60 sizes and closed without a mistake"
