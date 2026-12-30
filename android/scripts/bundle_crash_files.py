#!/usr/bin/env python3
# This Source Code Form is subject to the terms of the Mozilla Public
# License, v. 2.0. If a copy of the MPL was not distributed with this
# file, You can obtain one at https://mozilla.org/MPL/2.0/.
"""Put what Google Play reads crash stacks with inside a bundle, where the Android Gradle plugin puts
it and Play looks for it: R8's map of the renamed Java classes and the native libraries' function
names. Play keeps both to itself; phones never get them.

  bundle_crash_files.py add <built.aab> <unsigned.aab>
      Copies the bundle, without the signature it has, with the files the build job leaves next to
      it: <built.aab>.mapping and <built.aab>.symbols.zip (native_symbols.py). It goes without one
      that isn't there or can't be read, with a warning. sign.sh signs the copy: Play refuses a
      bundle with files added after that.
  bundle_crash_files.py check <bundle.aab>
      Fails, naming it, when the bundle lacks one of the two.

Nothing sends them through Play's API too: it refuses them for a bundle Play already has, and people
who sent both report that Play kept only the last one, or hid the one in the bundle.
"""

import os
import re
import shutil
import sys
import zipfile
import zlib

METADATA = "BUNDLE-METADATA/"
MAP = METADATA + "com.android.tools.build.obfuscation/proguard.map"
SYMBOLS = METADATA + "com.android.tools.build.debugsymbols/"
SIGNATURE = re.compile(r"META-INF/([^/]+\.(SF|RSA|DSA|EC)|MANIFEST\.MF)", re.I)
DATE = (2010, 1, 1, 0, 0, 0)   # as Chromium dates the rest


def add_entry(bundle, name, source):
    info = zipfile.ZipInfo(name, DATE)
    info.compress_type = zipfile.ZIP_DEFLATED
    with bundle.open(info, "w") as entry:
        shutil.copyfileobj(source, entry, 1 << 20)


def warn(path, why):
    print(f"warning: {path} {why}: Play Console can't read all of this bundle's crash stacks",
          file=sys.stderr)


def symbol_files(path):
    """The names in a symbols zip, after reading it through: a damaged one is found before any of it
    is in the bundle. None, with a warning, if it can't be used."""
    if not os.path.exists(path):
        return warn(path, "isn't there")
    try:
        with zipfile.ZipFile(path) as symbols:
            if damaged := symbols.testzip():
                return warn(path, f"has a damaged {damaged}")
            names = [name for name in symbols.namelist() if not name.endswith("/")]
    except (zipfile.BadZipFile, zlib.error) as e:
        return warn(path, f"can't be read ({e})")
    return names or warn(path, "is empty")


def add(built, unsigned):
    mapping, symbols_zip = f"{built}.mapping", f"{built}.symbols.zip"
    has_map = os.path.exists(mapping) and os.path.getsize(mapping) > 0
    if not has_map:
        warn(mapping, "is empty" if os.path.exists(mapping) else "isn't there")
    names = symbol_files(symbols_zip) or []
    with zipfile.ZipFile(built) as src, zipfile.ZipFile(unsigned, "w") as dst:
        for info in src.infolist():
            if SIGNATURE.fullmatch(info.filename):
                continue
            # Its own, should Chromium start to add them: a name can't be there twice.
            if (has_map and info.filename == MAP) or (names and info.filename.startswith(SYMBOLS)):
                continue
            dst.writestr(info, src.read(info.filename))
        if has_map:
            with open(mapping, "rb") as f:
                add_entry(dst, MAP, f)
        if names:
            with zipfile.ZipFile(symbols_zip) as symbols:
                for name in names:
                    with symbols.open(name) as f:
                        add_entry(dst, SYMBOLS + name, f)


def missing(path):
    """What of the two the bundle lacks, in words."""
    with zipfile.ZipFile(path) as bundle:
        names = bundle.namelist()
    return ([] if MAP in names else ["R8's map of the Java names"]) + (
        [] if any(name.startswith(SYMBOLS) for name in names) else ["the native function names"])


def main(argv):
    if len(argv) == 4 and argv[1] == "add":
        add(argv[2], argv[3])
        return 0
    if len(argv) == 3 and argv[1] == "check":
        lacks = missing(argv[2])
        if lacks:
            print(f"error: {argv[2]} lacks {' and '.join(lacks)}", file=sys.stderr)
        return 1 if lacks else 0
    print("usage: bundle_crash_files.py add <built.aab> <unsigned.aab> | check <bundle.aab>",
          file=sys.stderr)
    return 2


if __name__ == "__main__":
    sys.exit(main(sys.argv))
