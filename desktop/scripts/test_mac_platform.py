# This Source Code Form is subject to the terms of the Mozilla Public
# License, v. 2.0. If a copy of the MPL was not distributed with this
# file, You can obtain one at https://mozilla.org/MPL/2.0/.
"""Tests for the macOS platform entry's Metal check (desktop/platforms/mac.sh): it runs the Metal
compiler rather than only finding it, and when that fails it shows what xcrun said. A stand-in
xcrun on PATH plays the machine."""

import os
import shutil
import stat
import subprocess
import tempfile
import unittest

SCRIPTS = os.path.dirname(os.path.abspath(__file__))
REPO = os.path.dirname(os.path.dirname(SCRIPTS))


class MetalCheckTest(unittest.TestCase):
    def setUp(self):
        self.bin = tempfile.mkdtemp(prefix="lb-mac-metal-")
        self.addCleanup(shutil.rmtree, self.bin)

    def fake_xcrun(self, body):
        path = os.path.join(self.bin, "xcrun")
        with open(path, "w") as f:
            f.write("#!/bin/bash\n" + body + "\n")
        os.chmod(path, os.stat(path).st_mode | stat.S_IXUSR)

    def check(self):
        script = (
            f'source "{REPO}/chromium/scripts/lib.sh"; '
            f'source "{REPO}/desktop/platforms/mac.sh"; '
            "mac_check_metal && echo passed"
        )
        env = dict(os.environ, PATH=self.bin + os.pathsep + os.environ["PATH"])
        return subprocess.run(["bash", "-c", script], env=env, capture_output=True, text=True)

    def test_passes_when_metal_runs(self):
        self.fake_xcrun('[ "$1 $2" = "metal --version" ] && echo "Apple metal version 32023"')
        result = self.check()
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(result.stdout.strip(), "passed")

    def test_runs_metal_rather_than_finding_it(self):
        # `xcrun -f metal` finds a stub without the toolchain; only running it tells.
        self.fake_xcrun('[ "$1" = "-f" ] && { echo /usr/bin/metal; exit 0; }; exit 1')
        result = self.check()
        self.assertNotEqual(result.returncode, 0)
        self.assertNotIn("passed", result.stdout)

    def test_failure_shows_xcruns_output_and_the_hint(self):
        self.fake_xcrun('echo "error: cannot execute tool metal due to missing Metal Toolchain" >&2; exit 72')
        result = self.check()
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("missing Metal Toolchain", result.stderr)
        self.assertIn("xcodebuild -downloadComponent MetalToolchain", result.stderr)


if __name__ == "__main__":
    unittest.main()
