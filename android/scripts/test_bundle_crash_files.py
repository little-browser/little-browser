# This Source Code Form is subject to the terms of the Mozilla Public
# License, v. 2.0. If a copy of the MPL was not distributed with this
# file, You can obtain one at https://mozilla.org/MPL/2.0/.
"""Tests for bundle_crash_files.py on small bundles; test_sign_sh.py signs one."""

import os
import shutil
import subprocess
import sys
import tempfile
import unittest
import zipfile

SCRIPTS = os.path.dirname(os.path.abspath(__file__))

# Where the Android Gradle plugin puts them (PackageBundleTask), and so where Play looks.
MAP = "BUNDLE-METADATA/com.android.tools.build.obfuscation/proguard.map"
SYMBOLS = "BUNDLE-METADATA/com.android.tools.build.debugsymbols/"
# The app's own META-INF files aren't the bundle's signature.
OURS = {"base/dex/classes.dex": b"dex", "BundleConfig.pb": b"config",
        "base/root/META-INF/MANIFEST.MF": b"ours", "META-INF/services/x": b"ours"}
SIGNATURE = {"META-INF/MANIFEST.MF": b"m", "META-INF/CHROMIUM.SF": b"s", "META-INF/CHROMIUM.RSA": b"r",
             "META-INF/OTHER.DSA": b"d", "meta-inf/other.ec": b"e"}
NAMES = {"x86_64/libchrome.so.dbg": b"chrome names", "x86_64/liblinker.so.dbg": b"linker names"}


class BundleCrashFilesTest(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.mkdtemp(prefix="lb-bundle-crash-files-")
        self.addCleanup(shutil.rmtree, self.tmp)
        self.built = os.path.join(self.tmp, "ChromePublic.aab")
        self.unsigned = os.path.join(self.tmp, "unsigned.aab")
        self.zip(self.built, {**OURS, **SIGNATURE})
        self.write(".mapping", b"a.b -> c:\n" * 1000)
        self.zip(self.built + ".symbols.zip", NAMES)

    def zip(self, path, files):
        with zipfile.ZipFile(path, "w") as z:
            for name, data in files.items():
                z.writestr(name, data)

    def write(self, suffix, data):
        with open(self.built + suffix, "wb") as f:
            f.write(data)

    def run_script(self, *args):
        result = subprocess.run([sys.executable, os.path.join(SCRIPTS, "bundle_crash_files.py"), *args],
                                capture_output=True, text=True)
        self.assertNotIn("Traceback", result.stderr)
        return result

    def add(self):
        """(the copy's files, what the script warned of)"""
        result = self.run_script("add", self.built, self.unsigned)
        self.assertEqual(result.returncode, 0, result.stderr)
        with zipfile.ZipFile(self.unsigned) as z:
            self.assertEqual(len(z.namelist()), len(set(z.namelist())))
            return {name: z.read(name) for name in z.namelist()}, result.stderr

    def check(self):
        return self.run_script("check", self.unsigned)

    MAPPED = {MAP: b"a.b -> c:\n" * 1000}
    NAMED = {SYMBOLS + name: data for name, data in NAMES.items()}

    def test_both_go_in_and_the_signature_goes(self):
        self.assertEqual(self.add(), ({**OURS, **self.MAPPED, **self.NAMED}, ""))
        with zipfile.ZipFile(self.unsigned) as z:   # they are large
            self.assertEqual({z.getinfo(n).compress_type for n in (MAP, *self.NAMED)},
                             {zipfile.ZIP_DEFLATED})
        result = self.check()
        self.assertEqual((result.returncode, result.stderr), (0, ""))

    # Without one of them, or with one that is no use, the bundle goes on with the other.
    def test_a_missing_or_damaged_file_is_left_out_with_a_warning(self):
        def damaged_zip():
            with open(self.built + ".symbols.zip", "rb") as f:
                data = f.read()
            self.write(".symbols.zip", data.replace(b"linker names", b"linker nameX"))

        for suffix, break_it, why, left, lacks in (
                (".mapping", lambda: os.remove(self.built + ".mapping"), "isn't there",
                 self.NAMED, "R8's map of the Java names"),
                (".mapping", lambda: self.write(".mapping", b""), "is empty",
                 self.NAMED, "R8's map of the Java names"),
                (".symbols.zip", lambda: os.remove(self.built + ".symbols.zip"), "isn't there",
                 self.MAPPED, "the native function names"),
                (".symbols.zip", lambda: self.write(".symbols.zip", b"no zip"), "can't be read",
                 self.MAPPED, "the native function names"),
                (".symbols.zip", lambda: self.zip(self.built + ".symbols.zip", {}), "is empty",
                 self.MAPPED, "the native function names"),
                (".symbols.zip", damaged_zip, "has a damaged x86_64/liblinker.so.dbg",
                 self.MAPPED, "the native function names")):
            with self.subTest(why=why, suffix=suffix):
                self.write(".mapping", self.MAPPED[MAP])
                self.zip(self.built + ".symbols.zip", NAMES)
                break_it()
                files, warned = self.add()
                self.assertEqual(files, {**OURS, **left})
                self.assertIn(f"warning: {self.built}{suffix} {why}", warned)
                self.assertEqual(warned.count("\n"), 1)
                result = self.check()
                self.assertEqual(result.returncode, 1)
                self.assertEqual(result.stderr, f"error: {self.unsigned} lacks {lacks}\n")

    def test_without_either_the_check_names_both(self):
        os.remove(self.built + ".mapping")
        os.remove(self.built + ".symbols.zip")
        self.assertEqual(self.add()[0], OURS)
        self.assertIn("lacks R8's map of the Java names and the native function names",
                      self.check().stderr)

    # bundletool and Play refuse a bundle that names a file twice, or a folder.
    def test_never_a_file_twice_or_a_folder(self):
        self.zip(self.built, {**OURS, MAP: b"old", SYMBOLS + "x86_64/libchrome.so.sym": b"old"})
        self.zip(self.built + ".symbols.zip", {"x86_64/": b"", **NAMES})
        self.assertEqual(self.add()[0], {**OURS, **self.MAPPED, **self.NAMED})

    def test_usage(self):
        for args in ((), ("add", self.built), ("check",), ("other", self.built)):
            result = self.run_script(*args)
            self.assertEqual(result.returncode, 2, args)
            self.assertIn("usage: bundle_crash_files.py", result.stderr)


if __name__ == "__main__":
    unittest.main()
