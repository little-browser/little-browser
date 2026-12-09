#!/usr/bin/env python3
# This Source Code Form is subject to the terms of the Mozilla Public
# License, v. 2.0. If a copy of the MPL was not distributed with this
# file, You can obtain one at https://mozilla.org/MPL/2.0/.
"""Checks how our Chromium patch series are layered, without a Chromium tree.

    chromium/scripts/check_series.py

For chromium/patches (shared by every Chromium platform), desktop/patches and android/patches:
  - every series entry exists, and every .patch file is in the series;
  - a platform tag ("# [mac] …") names a platform the tree has (desktop/platforms/; Android none);
  - a patch that touches a platform's own files (macOS: .mm, *_mac.*, mac/, cocoa/; Android:
    *_android.*, android/) is tagged for that platform, so another platform's build skips it;
  - a patch for every platform never mixes the layers. Desktop: engine code, and view code (Views,
    Cocoa, WebUI pages and their handlers). Android: native code, and Java (the app layer).
    Strings (.grd, .grdp) go with either. A change that needs both is two patches, so another
    platform can take the engine half without the views (desktop/patches/README.md);
  - a shared patch holds engine code only, tagged or not: its view half goes in desktop/patches,
    its Java half in android/patches. Its platform tags name a desktop platform, android, or
    desktop (every desktop platform);
  - on every desktop platform that applies a patch, each file it touches reaches it with the same
    earlier patches of ours, so one set of line numbers fits them all: a patch for some platforms
    only goes after the patches the others apply to the same files. Only our series count; the
    ungoogled-chromium repos' patches differ by platform too, and check_patches.py (CI
    patch-check) applies everything for each platform. Android is left out: its tree has none of
    ungoogled's patches, so its line numbers differ from the desktop's anyway, and `git apply`
    takes them at an offset.
"""

import os
import re
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from check_patches import file_chunks, read_series  # noqa: E402

REPO = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
DESKTOP = os.path.join(REPO, "desktop")

STRINGS = re.compile(r"\.(grd|grdp)$")
DESKTOP_VIEW = re.compile(
    r"^(chrome/browser/ui/views/|ui/views/|chrome/browser/ui/cocoa/|chrome/browser/resources/"
    r"|ui/webui/resources/|chrome/browser/ui/webui/)")
PLATFORM_FILES = {
    "mac": re.compile(r"(\.mm$|_mac\.(cc|h|mm)$|/mac/|/cocoa/|_cocoa\.)"),
    "win": re.compile(r"(_win\.(cc|h)$|/win/)"),
    "linux": re.compile(r"(_linux\.(cc|h)$|/linux/)"),
    "android": re.compile(r"(_android\.(cc|h)$|/android/)"),
}


def desktop_layer(path):
    if STRINGS.search(path):
        return None
    return "view" if DESKTOP_VIEW.search(path) else "engine"


def android_layer(path):
    if STRINGS.search(path):
        return None
    return "Java" if path.endswith(".java") else "native"


# Where a shared patch's other layers go instead.
SHARED_ELSEWHERE = {"view": "desktop/patches", "Java": "android/patches"}


def shared_layer(path):
    if STRINGS.search(path):
        return None
    if path.endswith(".java"):
        return "Java"
    return desktop_layer(path)


def desktop_platforms():
    folder = os.path.join(DESKTOP, "platforms")
    return sorted(n[:-3] for n in os.listdir(folder) if n.endswith(".sh"))


def patch_targets(path):
    with open(path, errors="replace") as f:
        return [t for t, _ in file_chunks(f.read())]


def check_tree(patches_dir, platforms, layer_of, only=None):
    """The problems in one series, as messages. `platforms` are the tags it may use; a tree for one
    platform only (android/patches) passes none, and its own files need no tag. With `only`, no
    patch, tagged or not, may hold a layer but that one (the shared series: engine code)."""
    errors = []
    series_path = os.path.join(patches_dir, "series")
    entries = read_series(series_path)
    listed = {name for name, _ in entries}
    on_disk = set()
    for root, _, files in os.walk(patches_dir):
        for f in files:
            if f.endswith(".patch"):
                on_disk.add(os.path.relpath(os.path.join(root, f), patches_dir))
    for name in sorted(on_disk - listed):
        errors.append(f"{name}: not in {series_path}")

    for name, tag in entries:
        path = os.path.join(patches_dir, name)
        if not os.path.exists(path):
            errors.append(f"{name}: in the series but missing")
            continue
        if tag is not None and tag not in platforms:
            known = ", ".join(platforms) or "none"
            errors.append(f"{name}: tagged [{tag}], not a platform here (known: {known})")
        targets = patch_targets(path)
        for platform, pattern in PLATFORM_FILES.items():
            own = [t for t in targets if pattern.search(t)]
            if platform == "android" and not platforms:
                continue  # android/patches: every patch is Android's
            if own and tag != platform:
                errors.append(f"{name}: touches {platform}-only files ({', '.join(own)}); "
                              f"tag it [{platform}]")
        layers = {}
        for t in targets:
            layer = layer_of(t)
            if layer:
                layers.setdefault(layer, []).append(t)
        if tag is None and len(layers) > 1:
            detail = "; ".join(f"{k}: {', '.join(v)}" for k, v in sorted(layers.items()))
            errors.append(f"{name}: mixes {' and '.join(sorted(layers))} code ({detail}); "
                          f"split it into one patch per layer")
        if only:
            for layer, files in sorted(layers.items()):
                if layer != only:
                    errors.append(f"{name}: {layer} code ({', '.join(files)}) in a shared "
                                  f"patch; it goes in {SHARED_ELSEWHERE[layer]}")
    return errors


def check_order(applied):
    """The problems in the order platforms apply patches. `applied` maps each platform to the
    patches it applies, in order, as (series, patch, files it touches). A patch has one set of line
    numbers, so each file it touches must reach it with the same earlier patches on every platform
    that applies it: a patch for some platforms only goes after the patches that others apply to
    the same file."""
    seen = {}   # (series, patch, file) -> {earlier patches on that file: [platforms]}
    for platform, patches in sorted(applied.items()):
        before = {}
        for series, name, targets in patches:
            for t in dict.fromkeys(targets):   # a file in two sections of one patch counts once
                earlier = tuple(before.get(t, ()))
                seen.setdefault((series, name, t), {}).setdefault(earlier, []).append(platform)
                before.setdefault(t, []).append((series, name))
    errors = []
    for (series, name, target), variants in sorted(seen.items()):
        if len(variants) < 2:
            continue
        everywhere = set.intersection(*(set(e) for e in variants))
        some = sorted(set().union(*variants) - everywhere)
        detail = "; ".join(
            f"{', '.join(ps)}: after "
            f"{', '.join(f'{s}/{n}' for s, n in e if (s, n) not in everywhere) or 'none'}"
            for e, ps in sorted(variants.items(), key=lambda v: v[1]))
        # A patch in an earlier series can't follow this one there: it moves into this series.
        moves = ", ".join(f"{s}/{n}" + ("" if s == series else f" into {series}") for s, n in some)
        errors.append(f"{series}/{name}: {target} reaches it with other patches on each platform "
                      f"({detail}); move {moves} after it")
    return errors


def platform_order(trees):
    """For check_order: each platform's patches, from the series folders it applies in order.
    `trees` maps each platform to (label, folder) pairs."""
    applied = {}
    for platform, folders in trees.items():
        patches = []
        for label, folder in folders:
            for name, _ in read_series(os.path.join(folder, "series"), platform):
                path = os.path.join(folder, name)
                if os.path.exists(path):   # a missing one is check_tree's to report
                    patches.append((label, name, patch_targets(path)))
        applied[platform] = patches
    return applied


def our_platform_trees():
    """Every desktop platform's series folders, in the order its build applies them: the shared
    series, then the desktop's."""
    return {p: [("chromium/patches", os.path.join(REPO, "chromium", "patches")),
                ("desktop/patches", os.path.join(DESKTOP, "patches"))]
            for p in desktop_platforms()}


def check_repository():
    """The problems in our three series."""
    errors = [f"chromium: {e}" for e in
              check_tree(os.path.join(REPO, "chromium", "patches"),
                         desktop_platforms() + ["android", "desktop"], shared_layer,
                         only="engine")]
    errors += check_tree(os.path.join(DESKTOP, "patches"), desktop_platforms(), desktop_layer)
    errors += [f"android: {e}" for e in
               check_tree(os.path.join(REPO, "android", "patches"), [], android_layer)]
    errors += check_order(platform_order(our_platform_trees()))
    return errors


def main():
    errors = check_repository()
    if errors:
        print("\n".join(errors), file=sys.stderr)
        sys.exit(f"{len(errors)} problem(s) in the patch series")
    print("OK: shared, desktop and Android patch series are layered and ordered")


if __name__ == "__main__":
    main()
