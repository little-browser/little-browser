# This Source Code Form is subject to the terms of the Mozilla Public
# License, v. 2.0. If a copy of the MPL was not distributed with this
# file, You can obtain one at https://mozilla.org/MPL/2.0/.
"""Tests for build-sccache.sh with stand-ins for curl and cargo: a copy of the script pinned to a
stand-in crate, with stand-in patches beside it, so no download or Rust build runs."""

import hashlib
import io
import os
import re
import shutil
import stat
import subprocess
import tarfile
import tempfile
import unittest

SCRIPTS = os.path.dirname(os.path.abspath(__file__))
SCRIPT = os.path.join(SCRIPTS, "build-sccache.sh")
VERSION = re.search(r"(?m)^SCCACHE_VERSION=(\S+)$", open(SCRIPT).read()).group(1)

# Downloads the stand-in crate (CRATE) to curl's -o file, logging the address.
FAKE_CURL = """#!/bin/sh
out=""
while [ $# -gt 0 ]; do
  case "$1" in -o) out="$2"; shift 2 ;; -*) shift ;; *) echo "$1" >> "$LOG"; shift ;; esac
done
cp "$CRATE" "$out"
"""

# Logs its arguments and the patched source, then makes a binary in --target-dir.
FAKE_CARGO = """#!/bin/sh
echo "cargo $*" >> "$LOG"
manifest="" target=""
while [ $# -gt 0 ]; do
  case "$1" in --manifest-path) manifest="$2"; shift 2 ;; --target-dir) target="$2"; shift 2 ;;
  *) shift ;; esac
done
cat "$(dirname "$manifest")/src.txt" >> "$LOG"
[ -n "$FAIL_BUILD" ] && { echo "error[E0001]: it broke" >&2; exit 101; }
mkdir -p "$target/release"
printf '#!/bin/sh\\necho "sccache built"\\n' > "$target/release/sccache"
chmod +x "$target/release/sccache"
"""

PATCH = """# A stand-in patch.

--- a/src.txt
+++ b/src.txt
@@ -1,2 +1,3 @@
 one
+{line}
 two
"""


def write(path, text, executable=False):
    os.makedirs(os.path.dirname(path), exist_ok=True)
    with open(path, "w") as f:
        f.write(text)
    if executable:
        os.chmod(path, os.stat(path).st_mode | stat.S_IXUSR)


class BuildSccacheTest(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.mkdtemp(prefix="lb-build-sccache-")
        self.addCleanup(shutil.rmtree, self.tmp)
        self.crate = os.path.join(self.tmp, "fake.crate")
        with tarfile.open(self.crate, "w:gz") as tar:
            data = b"one\ntwo\n"
            info = tarfile.TarInfo(f"sccache-{VERSION}/src.txt")
            info.size = len(data)
            tar.addfile(info, io.BytesIO(data))
        with open(self.crate, "rb") as f:
            self.sha = hashlib.sha256(f.read()).hexdigest()
        # The script and lib.sh as chromium/scripts has them, beside chromium/sccache.
        self.scripts = os.path.join(self.tmp, "chromium", "scripts")
        os.makedirs(self.scripts)
        shutil.copy(os.path.join(SCRIPTS, "lib.sh"), self.scripts)
        self.patches = os.path.join(self.tmp, "chromium", "sccache")
        os.makedirs(self.patches)
        self.pin(self.sha)
        self.bin = os.path.join(self.tmp, "bin")
        write(os.path.join(self.bin, "curl"), FAKE_CURL, executable=True)
        write(os.path.join(self.bin, "cargo"), FAKE_CARGO, executable=True)
        self.log = os.path.join(self.tmp, "log")
        self.out = os.path.join(self.tmp, "out")

    def pin(self, sha):
        with open(SCRIPT) as f:
            text = f.read()
        text = re.sub(r"(?m)^SCCACHE_SHA256=\S+$", f"SCCACHE_SHA256={sha}", text)
        write(os.path.join(self.scripts, "build-sccache.sh"), text, executable=True)

    def run_script(self, *args, path=None, **env):
        run_env = dict(os.environ, LOG=self.log, CRATE=self.crate,
                       PATH=path or self.bin + os.pathsep + os.environ["PATH"], **env)
        return subprocess.run(["bash", os.path.join(self.scripts, "build-sccache.sh"), *args],
                              capture_output=True, text=True, env=run_env)

    def logged(self):
        if not os.path.exists(self.log):
            return ""
        with open(self.log) as f:
            return f.read()

    def test_it_builds_the_pinned_crate_with_the_patches_in_order(self):
        write(os.path.join(self.patches, "b.patch"), PATCH.format(line="from b"))
        # a's hunk goes in first, so b's applies on top of it only in name order.
        write(os.path.join(self.patches, "a.patch"), PATCH.format(line="from a").replace(
            "+++ b/src.txt\n@@ -1,2 +1,3 @@\n one\n+from a\n two",
            "+++ b/src.txt\n@@ -1,2 +1,3 @@\n one\n two\n+from a"))
        result = self.run_script(self.out)
        self.assertEqual(result.returncode, 0, result.stderr)
        log = self.logged()
        self.assertIn(f"https://static.crates.io/crates/sccache/sccache-{VERSION}.crate", log)
        self.assertIn("one\nfrom b\ntwo\nfrom a\n", log)
        self.assertRegex(log, r"cargo build .*--release --locked --no-default-features "
                              r"--features s3 ")
        self.assertIn("sccache built", result.stdout)
        self.assertTrue(os.access(os.path.join(self.out, "sccache"), os.X_OK))

    def test_the_real_patches_are_the_ones_it_applies(self):
        # Every file in chromium/sccache is a patch the script picks up.
        real = os.path.join(os.path.dirname(SCRIPTS), "sccache")
        names = sorted(os.listdir(real))
        self.assertTrue(names)
        for name in names:
            with self.subTest(name=name):
                self.assertTrue(name.endswith(".patch"))

    def test_a_failed_download_says_so(self):
        write(os.path.join(self.bin, "curl"), "#!/bin/sh\nexit 22\n", executable=True)
        result = self.run_script(self.out)
        self.assertNotEqual(result.returncode, 0)
        self.assertIn(f"couldn't download sccache-{VERSION}.crate", result.stderr)
        self.assertNotIn("cargo", self.logged())

    def test_a_crate_that_does_not_match_its_pin_is_refused(self):
        self.pin("0" * 64)
        result = self.run_script(self.out)
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("doesn't match its pinned SHA-256", result.stderr)
        self.assertNotIn("cargo", self.logged())
        self.assertFalse(os.path.exists(os.path.join(self.out, "sccache")))

    def test_a_patch_that_does_not_apply_stops_it(self):
        write(os.path.join(self.patches, "a.patch"),
              PATCH.format(line="x").replace(" one\n", " nothing like it\n"))
        result = self.run_script(self.out)
        self.assertNotEqual(result.returncode, 0)
        self.assertIn(f"a.patch doesn't apply to sccache {VERSION}", result.stderr)
        self.assertNotIn("cargo", self.logged())

    def test_a_failed_build_shows_cargos_log(self):
        result = self.run_script(self.out, FAIL_BUILD="1")
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("error[E0001]: it broke", result.stderr)
        self.assertIn(f"sccache {VERSION} didn't build", result.stderr)
        self.assertFalse(os.path.exists(os.path.join(self.out, "sccache")))

    def test_without_cargo_it_stops_before_downloading(self):
        os.remove(os.path.join(self.bin, "cargo"))
        result = self.run_script(self.out, path=self.bin + os.pathsep + "/usr/bin:/bin")
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("building sccache needs cargo", result.stderr)
        self.assertEqual(self.logged(), "")

    def test_it_needs_one_folder(self):
        for args in ((), (self.out, "more")):
            with self.subTest(args=args):
                result = self.run_script(*args)
                self.assertEqual(result.returncode, 1)
                self.assertIn("usage: build-sccache.sh <bin-dir>", result.stderr)


if __name__ == "__main__":
    unittest.main()
