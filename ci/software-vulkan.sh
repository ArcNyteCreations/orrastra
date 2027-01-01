#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Makes Mesa's software graphics driver quick on GitHub's slow Linux machines, as ci/software-vulkan.ps1 does on Windows, where the
# reason is told. Here the driver asks its compiler's library for the processor's name, so on an AMD processor a small library
# around the driver answers instead. It changes the system's list of drivers: for GitHub's build machines.
set -euo pipefail
[ "${GITHUB_ACTIONS:-}" ] || { echo "this is for GitHub's build machines (see CLAUDE.md)" >&2; exit 1; }

# so a log says which machine it was
sed -n '/^model name/{s/.*: //p;q}' /proc/cpuinfo
grep -q AuthenticAMD /proc/cpuinfo || exit 0

driver=/usr/lib/x86_64-linux-gnu/libvulkan_lvp.so
to=${RUNNER_TEMP:?}/software-vulkan
mkdir -p "$to"
cat > "$to/name.cpp" <<'C'
namespace llvm {
struct StringRef { const char *data; unsigned long length; };
namespace sys { StringRef getHostCPUName() { return {"skylake", 7}; } }
}
C
name=_ZN4llvm3sys14getHostCPUNameEv
if [[ $(nm -D --undefined-only "$driver") != *"$name"* ]]; then
    echo "this driver asks for the processor's name in another way: look whether an EPYC 7763 still makes programs slowly without this" >&2
    exit 1
fi
g++ -shared -fPIC -o "$to/libvulkan_lvp_named.so" "$to/name.cpp" -Wl,--no-as-needed "$driver"
sudo sed -i "s|\"library_path\": \"[^\"]*\"|\"library_path\": \"$to/libvulkan_lvp_named.so\"|" /usr/share/vulkan/icd.d/lvp_icd*.json
grep -q "$to" /usr/share/vulkan/icd.d/lvp_icd*.json || { echo "the list of drivers looks different" >&2; exit 1; }
