#!/usr/bin/env python3
# This Source Code Form is subject to the terms of the Mozilla Public
# License, v. 2.0. If a copy of the MPL was not distributed with this
# file, You can obtain one at https://mozilla.org/MPL/2.0/.
"""Pack the names of the functions in a bundle's native libraries, for Google Play to read its crash
stacks with (bundle_crash_files.py puts them in the bundle).

    android/scripts/native_symbols.py <Chromium src> <out dir> <bundle.aab> <symbols.zip>

The libraries the build links are stripped in the bundle; it keeps each one unstripped, in
<out dir>/lib.unstripped, or exe.unstripped for a program shipped as a library (Crashpad's
trampoline). The zip has those without their code, as the Android Gradle plugin makes
them for Play: <ABI>/<library>.dbg, from `objcopy --only-keep-debug`. A library the build only
copies in has no unstripped file and is left out. One whose build ID isn't the bundle's is from
another link, and its names would be wrong: that stops the script, and so does a bundle whose
libchrome.so has no unstripped file.
"""

import os
import re
import struct
import subprocess
import sys
import tempfile
import zipfile

LIBRARY = re.compile(r"[^/]+/lib/([^/]+)/([^/]+\.so)")
MAIN_LIBRARY = "libchrome.so"
PT_NOTE = 4
NT_GNU_BUILD_ID = 3
UNSTRIPPED = ("lib.unstripped", "exe.unstripped")


class SymbolsError(Exception):
    pass


def build_id(f):
    """The build ID, in hex, of the 64-bit little-endian ELF file open as <f>; None without one."""
    head = f.read(64)
    if len(head) < 64 or head[:6] != b"\x7fELF\x02\x01":
        raise SymbolsError("not a 64-bit ELF file")
    offset, = struct.unpack_from("<Q", head, 32)
    size, count = struct.unpack_from("<HH", head, 54)
    f.seek(offset)
    table = f.read(size * count)
    for i in range(count):
        kind, _, start, _, _, length = struct.unpack_from("<IIQQQQ", table, i * size)
        if kind != PT_NOTE:
            continue
        f.seek(start)
        notes, at = f.read(length), 0
        while at + 12 <= len(notes):
            name_size, desc_size, note = struct.unpack_from("<III", notes, at)
            name = at + 12
            desc = name + (name_size + 3) // 4 * 4
            if note == NT_GNU_BUILD_ID and notes[name:name + name_size] == b"GNU\0":
                return notes[desc:desc + desc_size].hex()
            at = desc + (desc_size + 3) // 4 * 4
    return None


def libraries(bundle, out):
    """[(ABI, name, unstripped file)] of the bundle's libraries that the build linked."""
    found = {}
    for entry in bundle.namelist():
        match = LIBRARY.fullmatch(entry)
        paths = [os.path.join(out, folder, match[2]) for folder in UNSTRIPPED] if match else []
        path = next(filter(os.path.exists, paths), None)
        if not path:
            continue
        try:
            with bundle.open(entry) as shipped, open(path, "rb") as whole:
                ids = build_id(shipped), build_id(whole)
        except (SymbolsError, struct.error) as e:
            raise SymbolsError(f"{entry} or {path}: {e}")
        if ids[0] is None or ids[0] != ids[1]:
            raise SymbolsError(f"{path} (build ID {ids[1]}) isn't the bundle's {entry} ({ids[0]})")
        found[match[1], match[2]] = path
    return [(abi, name, path) for (abi, name), path in sorted(found.items())]


def pack(src, out, aab, dest):
    objcopy = os.path.join(src, "third_party/llvm-build/Release+Asserts/bin/llvm-objcopy")
    with zipfile.ZipFile(aab) as bundle:
        found = libraries(bundle, out)
    if MAIN_LIBRARY not in [name for _, name, _ in found]:
        raise SymbolsError(f"no unstripped {MAIN_LIBRARY} for {aab} in {out}/lib.unstripped")
    # Next to <dest>, so a failure leaves no half a zip under its name.
    with tempfile.TemporaryDirectory(dir=os.path.dirname(os.path.abspath(dest))) as tmp:
        part = os.path.join(tmp, "symbols.zip")
        with zipfile.ZipFile(part, "w", zipfile.ZIP_DEFLATED) as symbols:
            for abi, name, path in found:
                names = os.path.join(tmp, name)
                subprocess.run([objcopy, "--only-keep-debug", path, names], check=True)
                symbols.write(names, f"{abi}/{name}.dbg")
                os.remove(names)
        os.replace(part, dest)
    return [f"{abi}/{name}" for abi, name, _ in found]


def main(argv):
    if len(argv) != 5:
        print("usage: native_symbols.py <Chromium src> <out dir> <bundle.aab> <symbols.zip>",
              file=sys.stderr)
        return 2
    try:
        packed = pack(*argv[1:])
    except (SymbolsError, OSError, subprocess.CalledProcessError, zipfile.BadZipFile) as e:
        print(f"error: native_symbols: {e}", file=sys.stderr)
        return 1
    print(f"native_symbols: {argv[4]}: {', '.join(packed)}")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
