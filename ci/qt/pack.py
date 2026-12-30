# SPDX-License-Identifier: GPL-3.0-or-later
"""Puts what orrastra-qt.exe needs of Qt beside it: the parts its QML files name, every DLL those ask for, and the licences.
    python ci/qt/pack.py QT_FOLDER FOLDER_WITH_THE_PROGRAM
Needs llvm-readobj."""

import json
import re
import shutil
import subprocess
import sys
from pathlib import Path

qt, out = Path(sys.argv[1]).resolve(), Path(sys.argv[2]).resolve()
here = Path(__file__).resolve().parent
lib = qt / "Library/lib/qt6"
# looks we don't use; ours is made from Basic
LOOKS = ("Universal", "Material", "Imagine", "Fusion", "Windows")
PLUGINS = ["platforms/qwindows.dll", "imageformats/qsvg.dll", "iconengines/qsvgicon.dll"]


def said(*command):
    return subprocess.run([str(c) for c in command], check=True, capture_output=True, text=True).stdout


def scan():
    """The QML modules in use, as Qt itself finds them."""
    scanner = shutil.which("qmlimportscanner", path=str(lib)) or "qmlimportscanner"
    found = json.loads(said(scanner, "-rootPath", here.parents[1] / "crates/app-qt/qml", "-importPath", lib / "qml"))
    paths = {m["relativePath"] for m in found if m.get("path")}
    return sorted(p for p in paths if not (p.startswith("QtQuick/Controls/") and p.split("/")[2] in LOOKS))


copied = {}  # what we ship: its place in Qt's folder


def take(source, to):
    to.parent.mkdir(parents=True, exist_ok=True)
    shutil.copyfile(source, to)
    copied[to] = source


for module in scan():
    for file in (lib / "qml" / module).iterdir():
        if file.is_file() and file.suffix in (".dll", ".qml", ".js", "") and not file.name.endswith("d.pdb"):
            take(file, out / "qml" / module / file.name)
for plugin in PLUGINS:
    take(lib / "plugins" / plugin, out / "plugins" / plugin)
(out / "qt.conf").write_text("[Paths]\nPrefix = .\nPlugins = plugins\nQmlImports = qml\n")

# every DLL that is asked for, and what those ask for
ask = [out / "orrastra-qt.exe", *[f for f in copied if f.suffix == ".dll"]]
seen, windows = set(), set()
while ask:
    listed = said("llvm-readobj", "--needed-libs", ask.pop())
    for name in re.findall(r"^\s+(\S+\.dll)\s*$", listed, re.M | re.I):
        if name.lower() in seen:
            continue
        seen.add(name.lower())
        if name.lower().startswith(("api-ms-win-", "msvcp140", "vcruntime140")):
            windows.add(name)  # the last two are Microsoft's C++ runtime, which nearly every PC has and which isn't free
            continue
        source = qt / "Library/bin" / name
        if not source.is_file():
            windows.add(name)
            continue
        take(source, out / source.name)
        ask.append(source)
print("from Windows:", *sorted(windows, key=str.lower))

# whose files those are, with their licences and where their source is
ours = {source.relative_to(qt).as_posix().lower() for source in copied.values()}
lines = [
    "Orrastra's Qt Quick window uses these free libraries, built by conda-forge and not changed by us.",
    "Their licences are in this folder. Qt is under the LGPL 3: its DLLs can be swapped for your own build of them.",
    "",
]
for about in sorted((qt / "conda-meta").glob("*.json")):
    about = json.loads(about.read_text(encoding="utf-8"))
    if not ours.intersection(f.lower() for f in about["files"]):
        continue
    package = Path(about["extracted_package_dir"]) / "info"
    texts = [f for f in (package / "licenses").rglob("*") if f.is_file()]
    if not texts:
        sys.exit(f"{about['name']} comes without its licence")
    for text in texts:
        to = out / "QT_LICENCES" / about["name"] / text.name
        to.parent.mkdir(parents=True, exist_ok=True)
        shutil.copyfile(text, to)
    recipe = next(f for n in ("rendered_recipe.yaml", "meta.yaml") for f in (package / "recipe").glob(n))
    source = re.search(r"\burl:\s*(?:-\s*)?(\S+)", recipe.read_text(encoding="utf-8"))
    lines += [f"{about['name']} {about['version']}: {about['license']}", f"    source: {source[1] if source else about['url']}"]
sboms = [f for part in ("qtbase", "qtdeclarative", "qtsvg") for f in (lib / "sbom").glob(f"{part}-*.spdx")]
for file in sboms:  # what Qt itself contains of others
    shutil.copyfile(file, out / "QT_LICENCES" / file.name)
(out / "QT_LICENCES" / "README.txt").write_text("\n".join(lines) + "\n", encoding="utf-8")
print("\n".join(lines), f"\n{len(copied)} files, {sum(f.stat().st_size for f in copied) / 1e6:.0f} MB")
