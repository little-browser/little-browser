#!/usr/bin/env python3
# This Source Code Form is subject to the terms of the Mozilla Public
# License, v. 2.0. If a copy of the MPL was not distributed with this
# file, You can obtain one at https://mozilla.org/MPL/2.0/.
"""Packs what compiling Chrome's Java needs into one archive, for compiling our Java and the Java
our patches change on a machine that can't build Chromium for Android (javac against it takes
seconds; the full build takes an hour).

  java_classpath.py <out dir> <archive.tar.gz>

The archive holds, relative to the source root (the out dir's grandparent, src/): chrome_java's own
jar, every jar its build config and our Java's name (their compile classpaths, the Android SDK's
included), a few more that files our patches change need (OTHER_JARS), the generated sources under the out dir (.srcjar: R classes,
JNI glue, enums), those build configs, and classpath.txt, the jars in order. Paths outside the
source root are left out. The jars hold interfaces only: enough to compile against, not to run.
Without a config or without any jars it packs nothing and fails.
"""

import json
import os
import sys
import tarfile

# What Chromium's own javac step reads, so written for every target compiled from source, whatever
# the GN args. The plain .build_config.json isn't: a library has one only if a later step, such as
# a bytecode rewriter, needs its full jars.
CONFIGS = [
    "gen/chrome/android/chrome_java.javac.build_config.json",
    "gen/lb/android/java.javac.build_config.json",
    "gen/lb/android/shell_java.javac.build_config.json",
]

# chrome_java's own classes, which its config doesn't name: a Chrome file alone needs the rest.
OWN_JAR = "obj/chrome/android/chrome_java.turbine.jar"

# Of the libraries chrome_java doesn't depend on that have files our patches change.
OTHER_JARS = [
    "obj/chrome/android/features/keyboard_accessory/internal/internal_java.turbine.jar",
    "obj/chrome/browser/keyboard_accessory/android/internal/java.turbine.jar",
    "obj/components/browser_ui/bottomsheet/android/internal/java.turbine.jar",
]


def jars_in(value):
    """Every .jar path in a build config value (a string, a list, or a dict of them)."""
    if isinstance(value, str):
        return [value] if value.endswith(".jar") else []
    if isinstance(value, list):
        return [jar for item in value for jar in jars_in(item)]
    if isinstance(value, dict):
        return [jar for item in value.values() for jar in jars_in(item)]
    return []


def classpath(out_dir):
    """The jars, relative to out_dir: chrome_java's own first (a smaller copy of its R class is in
    a later one), the configs' in their order, without duplicates, and OTHER_JARS."""
    jars = [OWN_JAR]
    missing = [c for c in CONFIGS if not os.path.exists(os.path.join(out_dir, c))]
    if missing:
        sys.exit(f"java_classpath: packed nothing: no {', '.join(missing)} in {out_dir}")
    for config in CONFIGS:
        with open(os.path.join(out_dir, config)) as f:
            data = json.load(f)
        for jar in jars_in(data):
            if jar not in jars:
                jars.append(jar)
    return jars + [jar for jar in OTHER_JARS if jar not in jars]


def srcjars(out_dir):
    found = []
    for root, _, files in os.walk(os.path.join(out_dir, "gen")):
        found += [os.path.relpath(os.path.join(root, f), out_dir) for f in files
                  if f.endswith(".srcjar")]
    return sorted(found)


def main(out_dir, archive):
    src_root = os.path.dirname(os.path.dirname(os.path.abspath(out_dir)))

    def in_root(path):
        """`path` (relative to out_dir) relative to the source root; None outside it."""
        rel = os.path.relpath(os.path.join(os.path.abspath(out_dir), path), src_root)
        return None if rel.startswith("..") else rel

    named = classpath(out_dir)
    built = [j for j in named if os.path.exists(os.path.join(out_dir, j))]
    if len(built) < len(named):   # a build that failed partway
        print(f"java_classpath: {len(named) - len(built)} of {len(named)} jars weren't built",
              file=sys.stderr)
    jars = [in_root(j) for j in built if in_root(j)]
    if not jars:
        sys.exit("java_classpath: packed nothing: no jars")
    configs = [in_root(c) for c in CONFIGS]
    sources = [in_root(s) for s in srcjars(out_dir)]
    with tarfile.open(archive, "w:gz") as tar:
        for path in jars + sources + configs:
            tar.add(os.path.join(src_root, path), arcname=path)
        listing = os.path.join(out_dir, "classpath.txt")
        with open(listing, "w") as f:
            f.write("\n".join(jars) + "\n")
        tar.add(listing, arcname="classpath.txt")
    size = sum(os.path.getsize(os.path.join(src_root, p)) for p in jars + sources)
    print(f"java_classpath: {len(jars)} jars, {len(sources)} srcjars, {size >> 20} MiB "
          f"before compression, {os.path.getsize(archive) >> 20} MiB packed")


if __name__ == "__main__":
    main(*sys.argv[1:])
