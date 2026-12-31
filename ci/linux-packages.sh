#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Installs packages on GitHub's Linux machines: linux-packages.sh FOLDER PACKAGE...
# The build keeps the folder between runs, so Ubuntu's servers are asked only when it is empty. The nearest of them is slow
# at times, 15 minutes instead of seconds, so after a minute and a half another is asked. What is only recommended stays out.
set -euo pipefail
folder=$1; shift

fetch() {
    sudo timeout "$1" sh -c 'folder=$1; shift
        apt-get update -q && apt-get install -y -q --no-install-recommends --download-only -o Dir::Cache::archives="$folder" "$@"' \
        sh "$folder" "${@:2}"
}

mkdir -p "$folder"
folder=$(realpath "$folder")
if ! compgen -G "$folder/*.deb" > /dev/null; then
    if ! fetch 90 "$@"; then
        echo "The nearest server is too slow or away: on to the next"
        if [ -f /etc/apt/apt-mirrors.txt ]; then sudo sed -i '/azure/d' /etc/apt/apt-mirrors.txt; fi
        fetch 400 "$@"
    fi
    sudo rm -rf "$folder/partial" "$folder/lock"
    sudo chown -R "$(id -u)" "$folder"
fi
# Without the servers' lists: apt would rather load a package anew than take the file at hand.
nothing=$(mktemp -d)
sudo apt-get install -y -q --no-install-recommends -o Dir::State::lists="$nothing" -o Dir::Cache::pkgcache= -o Dir::Cache::srcpkgcache= \
    "$folder"/*.deb
