#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Runs the debug program under Vulkan's checker while its window is resized, hidden and closed. The program fails by itself
# when the checker found a mistake. Needs xvfb, openbox, xdotool, wmctrl and a Vulkan driver:
#     xvfb-run -a -s "-screen 0 1600x1000x24 -noreset" ci/see-window.sh target/debug/orrastra
# Without -noreset the screen starts anew when its last program leaves, and can take openbox along while that starts.
# With ORRASTRA_PLAIN_WINDOW set, the same without VK_EXT_swapchain_maintenance1, which not every driver has.
set -euo pipefail
export ORRASTRA_NEED_CHECKER=1
openbox & manager=$!
timeout 30 sh -c "until wmctrl -m; do sleep 0.1; done" >/dev/null 2>&1  # it can miss a window that opens while it starts
"$1" & app=$!
trap 'kill $app $manager 2>/dev/null || true' EXIT
window=$(timeout 30 xdotool search --sync --onlyvisible --name '^Orrastra - ' | head -1)
RANDOM=1
for _ in $(seq 60); do
    xdotool windowsize "$window" $((RANDOM % 1500 + 1)) $((RANDOM % 900 + 1))
    sleep 0.03
done
xdotool windowminimize "$window"
sleep 0.5
xdotool windowactivate --sync "$window" windowsize "$window" 640 480
sleep 1
wmctrl -c "Orrastra - "
for _ in $(seq 50); do kill -0 $app 2>/dev/null || break; sleep 0.2; done
if kill -0 $app 2>/dev/null; then echo "it did not close"; exit 1; fi
wait $app  # its own exit code
echo "opened, followed 60 sizes and closed without a mistake"
