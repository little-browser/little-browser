# This Source Code Form is subject to the terms of the Mozilla Public
# License, v. 2.0. If a copy of the MPL was not distributed with this
# file, You can obtain one at https://mozilla.org/MPL/2.0/.
"""Tests for native_symbols.py on small ELF files, with objcopy replaced."""

import io
import os
import shutil
import struct
import subprocess
import sys
import tempfile
import unittest
import zipfile

SCRIPTS = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, SCRIPTS)
import native_symbols  # noqa: E402
from testing import executable  # noqa: E402

OURS, OTHER = b"\x01" * 20, b"\x02" * 20


def note(kind, name, desc):
    def padded(data):
        return data + b"\0" * (-len(data) % 4)
    return struct.pack("<III", len(name), len(desc), kind) + padded(name) + padded(desc)


# Notes that aren't the build ID: Android's, others of the GNU name or the build ID's number, and one
# whose name and contents need padding.
OTHER_NOTES = (note(1, b"Android\0", b"\x1d\0\0\0") + note(1, b"GNU\0", b"\x09" * 4)
               + note(3, b"Else\0", b"\x09" * 4) + note(2, b"Crashpad\0", b"12345"))


def elf(build_id=OURS, body=b"code", before=OTHER_NOTES):
    """A 64-bit ELF file with a loaded segment and a note segment: <before>, then the build ID."""
    notes = before + (note(3, b"GNU\0", build_id) if build_id else b"")
    head = b"\x7fELF\x02\x01\x01" + b"\0" * 9 + struct.pack(
        "<HHIQQQIHHHHHH", 3, 183, 1, 0, 64, 0, 0, 64, 56, 2, 0, 0, 0)
    start = 64 + 2 * 56
    return (head + struct.pack("<IIQQQQQQ", 1, 5, 0, 0, 0, start, start, 4096)
            + struct.pack("<IIQQQQQQ", 4, 4, start, start, start, len(notes), len(notes), 4)
            + notes + body)


class BuildIdTest(unittest.TestCase):
    def test_reads_the_gnu_build_id(self):
        self.assertEqual(native_symbols.build_id(io.BytesIO(elf())), OURS.hex())
        self.assertEqual(native_symbols.build_id(io.BytesIO(elf(OTHER, before=b""))), OTHER.hex())

    def test_a_file_without_one(self):
        self.assertIsNone(native_symbols.build_id(io.BytesIO(elf(None))))

    def test_what_isnt_a_64_bit_elf_file(self):
        for data in (b"", b"PK\x03\x04" + b"\0" * 80, b"\x7fELF\x01\x01" + b"\0" * 80):
            with self.assertRaises(native_symbols.SymbolsError):
                native_symbols.build_id(io.BytesIO(data))


class PackTest(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.mkdtemp(prefix="lb-native-symbols-")
        self.addCleanup(shutil.rmtree, self.tmp)
        self.objcopy('printf "names of " > "$3" && cat "$2" >> "$3"')
        self.out = os.path.join(self.tmp, "out")
        for folder in native_symbols.UNSTRIPPED:
            os.makedirs(os.path.join(self.out, folder))
        self.aab = os.path.join(self.tmp, "ChromePublic.aab")
        self.dest = os.path.join(self.out, "symbols.zip")

    def objcopy(self, body):
        executable(os.path.join(self.tmp, "third_party/llvm-build/Release+Asserts/bin/llvm-objcopy"),
                   f'#!/bin/sh\n[ "$1" = --only-keep-debug ] || exit 9\n{body}\n')

    def bundle(self, abi="arm64-v8a", **unstripped):
        """A bundle of three libraries, the last not linked by the build, and the unstripped files."""
        with zipfile.ZipFile(self.aab, "w", zipfile.ZIP_DEFLATED) as z:
            z.writestr(f"base/lib/{abi}/libchrome.so", elf())
            z.writestr(f"base/lib/{abi}/liblinker.so", elf(OTHER))
            z.writestr(f"xr/lib/{abi}/libcopied.so", elf())
            z.writestr("base/dex/classes.dex", b"dex")
        for name, data in unstripped.items():
            with open(os.path.join(self.out, "lib.unstripped", f"{name}.so"), "wb") as f:
                f.write(data)

    def run_script(self):
        return subprocess.run([sys.executable, os.path.join(SCRIPTS, "native_symbols.py"),
                               self.tmp, self.out, self.aab, self.dest],
                              capture_output=True, text=True)

    def assert_stops(self, message):
        result = self.run_script()
        self.assertEqual(result.returncode, 1, result.stdout)
        self.assertIn(message, result.stderr)
        self.assertNotIn("Traceback", result.stderr)
        # Nothing half made.
        self.assertEqual(sorted(os.listdir(self.out)), sorted(native_symbols.UNSTRIPPED))

    def test_packs_each_linked_library_by_abi(self):
        whole = elf(body=b"names")
        self.bundle(libchrome=whole, liblinker=elf(OTHER), libunused=elf())
        result = self.run_script()
        self.assertEqual(result.returncode, 0, result.stderr)
        with zipfile.ZipFile(self.dest) as z:
            self.assertEqual(z.namelist(),
                             ["arm64-v8a/libchrome.so.dbg", "arm64-v8a/liblinker.so.dbg"])
            self.assertEqual(z.read("arm64-v8a/libchrome.so.dbg"), b"names of " + whole)
            self.assertEqual({i.compress_type for i in z.infolist()}, {zipfile.ZIP_DEFLATED})
        self.assertEqual(sorted(os.listdir(self.out)),
                         sorted((*native_symbols.UNSTRIPPED, "symbols.zip")))

    def test_the_folder_is_the_bundles_abi(self):
        self.bundle(abi="x86_64", libchrome=elf())
        self.assertEqual(self.run_script().returncode, 0)
        with zipfile.ZipFile(self.dest) as z:
            self.assertEqual(z.namelist(), ["x86_64/libchrome.so.dbg"])

    # Crashpad's trampoline: built as a program, shipped as a library.
    def test_a_program_shipped_as_a_library(self):
        self.bundle(libchrome=elf())
        with open(os.path.join(self.out, "exe.unstripped/liblinker.so"), "wb") as f:
            f.write(elf(OTHER))
        self.assertEqual(self.run_script().returncode, 0)
        with zipfile.ZipFile(self.dest) as z:
            self.assertEqual(z.namelist(),
                             ["arm64-v8a/libchrome.so.dbg", "arm64-v8a/liblinker.so.dbg"])

    def test_a_library_from_another_link_stops(self):
        self.bundle(libchrome=elf(OTHER))
        self.assert_stops(f"(build ID {OTHER.hex()}) isn't the bundle's")

    def test_libraries_without_a_build_id_stop(self):
        self.bundle(libchrome=elf(None))
        with zipfile.ZipFile(self.aab, "w") as z:
            z.writestr("base/lib/arm64-v8a/libchrome.so", elf(None))
        self.assert_stops("isn't the bundle's")

    def test_no_unstripped_libchrome_stops(self):
        self.bundle(liblinker=elf(OTHER))
        self.assert_stops("no unstripped libchrome.so")

    def test_a_failed_objcopy_stops(self):
        self.bundle(libchrome=elf())
        self.objcopy("exit 1")
        self.assert_stops("llvm-objcopy")

    def test_no_bundle_stops(self):
        self.assert_stops("ChromePublic.aab")

    def test_what_isnt_a_bundle_stops(self):
        with open(self.aab, "wb") as f:
            f.write(b"not a zip")
        self.assert_stops("not a zip file")

    def test_a_library_cut_short_stops(self):
        self.bundle(libchrome=elf()[:100])
        self.assert_stops("base/lib/arm64-v8a/libchrome.so or ")

    def test_usage(self):
        result = subprocess.run([sys.executable, os.path.join(SCRIPTS, "native_symbols.py"), "x"],
                                capture_output=True, text=True)
        self.assertEqual(result.returncode, 2)
        self.assertIn("usage: native_symbols.py", result.stderr)


if __name__ == "__main__":
    unittest.main()
