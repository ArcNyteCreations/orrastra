#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Puts Qt into a new folder, from the packages listed beside this file, each checked against its checksum:
#     ci/qt/get.sh FOLDER
# Then build with QMAKE set to FOLDER/bin/qmake6 (Linux) or FOLDER/Library/bin/qmake6.exe (Windows).
# To take a newer Qt: `micromamba create --dry-run --json --platform win-64 -c conda-forge qt6-main=VERSION
# libvulkan-headers` names the packages (Linux: linux-64, and the headers from the system).
set -euo pipefail
case "$(uname -s)" in
    Linux) kind=linux-64 sum=73ffc9f5294c552c6abf3c647a014e3076a19e6dccd01286302e923a1cba9d1d ;;
    *) kind=win-64 sum=6435d25936a58e4c23c83429f5e9d925405929725a10107aa2c6b38527eadb79 ;;
esac
here=$(cd "$(dirname "$0")" && pwd)
tool=$(mktemp -d)/micromamba.exe
curl -sSfL --retry 3 -o "$tool" "https://github.com/mamba-org/micromamba-releases/releases/download/2.10.0-1/micromamba-$kind$([ $kind = win-64 ] && echo .exe)"
echo "$sum  $tool" | sha256sum -c
chmod +x "$tool"
"$tool" create -y -q -r "$1-packages" -p "$1" --file "$here/$kind.txt"
# cxx-qt starts Qt's tools without a PATH, so on Windows their DLLs have to lie beside them
if [ $kind = win-64 ]; then
    for tools in lib/qt6 lib/qt6/bin; do cp "$1"/Library/bin/*.dll "$1/Library/$tools/"; done
fi
