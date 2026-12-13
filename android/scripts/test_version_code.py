# This Source Code Form is subject to the terms of the Mozilla Public
# License, v. 2.0. If a copy of the MPL was not distributed with this
# file, You can obtain one at https://mozilla.org/MPL/2.0/.
"""Tests for version_code.py: a release's Android version code, which must grow with every
Chromium version and every revision on it, and fit in what Google Play takes."""

import os
import subprocess
import sys
import unittest

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import version_code as vc  # noqa: E402

SCRIPT = os.path.join(os.path.dirname(os.path.abspath(__file__)), "version_code.py")


class VersionCodeTest(unittest.TestCase):
    def test_codes(self):
        self.assertEqual(vc.version_code("158.0.8127.107-1", "arm64"), 812710704)
        self.assertEqual(vc.version_code("158.0.8127.107-3", "arm64"), 812710724)
        self.assertEqual(vc.version_code("158.0.8127.107-10", "x64"), 812710799)
        self.assertEqual(vc.version_code("158.0.8127.8-1", "x64"), 812700809)

    # A build without a release has ChromePublic's own code (android_chrome_version.py's
    # CHROME_VERSION_CODE: ABI digit 2 for arm64, 8 for x64), below every release on its Chromium.
    def test_a_build_without_a_release_is_below_every_release(self):
        self.assertEqual(vc.version_code("158.0.8127.88-1", "arm64"), 812708804)
        self.assertGreater(vc.version_code("158.0.8127.88-1", "arm64"), 812708802)
        self.assertGreater(vc.version_code("158.0.8127.88-1", "x64"), 812708808)

    def test_codes_grow(self):
        order = ["158.0.8127.88-10", "158.0.8127.107-1", "158.0.8127.107-2", "158.0.8127.107-10",
                 "158.0.8128.0-1", "159.0.8200.5-1"]
        for cpu in vc.ABI_DIGIT:
            codes = [vc.version_code(r, cpu) for r in order]
            self.assertEqual(codes, sorted(set(codes)), cpu)

    # Every revision and CPU of one Chromium version has its own code.
    def test_codes_are_distinct(self):
        codes = {vc.version_code(f"158.0.8127.107-{r}", cpu)
                 for r in range(1, 11) for cpu in vc.ABI_DIGIT}
        self.assertEqual(len(codes), 20)

    def test_x64_is_above_arm64_on_the_same_release(self):
        self.assertGreater(vc.version_code("158.0.8127.107-1", "x64"),
                           vc.version_code("158.0.8127.107-1", "arm64"))

    def test_not_a_release(self):
        for release in ("158.0.8127.107", "158.0.8127.107-0", "158.0.8127.107-11",
                        "158.0.8127.107-01", "v158.0.8127.107-1", "158.0.8127-1", "158.0.8127.1000-1"):
            with self.assertRaises(ValueError, msg=release):
                vc.version_code(release, "arm64")

    def test_another_cpu(self):
        for cpu in ("arm", "x86", "aarch64", "x86_64"):
            with self.assertRaises(ValueError, msg=cpu):
                vc.version_code("158.0.8127.107-1", cpu)

    def test_play_limit(self):
        self.assertEqual(vc.version_code("300.0.20999.999-10", "x64"), 2099999999)
        with self.assertRaisesRegex(ValueError, "above Google Play's 2100000000"):
            vc.version_code("300.0.21000.0-1", "arm64")

    def test_command_line(self):
        out = subprocess.run([sys.executable, SCRIPT, "158.0.8127.107-3", "x64"],
                             capture_output=True, text=True, check=True).stdout
        self.assertEqual(out, "812710729\n")
        result = subprocess.run([sys.executable, SCRIPT, "158.0.8127.107-11", "x64"],
                                capture_output=True, text=True)
        self.assertEqual(result.returncode, 1)
        self.assertIn("not <Chromium version>-<revision 1 to 10>", result.stderr)
        result = subprocess.run([sys.executable, SCRIPT], capture_output=True, text=True)
        self.assertEqual(result.returncode, 2)


if __name__ == "__main__":
    unittest.main()
