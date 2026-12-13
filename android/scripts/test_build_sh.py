# This Source Code Form is subject to the terms of the Mozilla Public
# License, v. 2.0. If a copy of the MPL was not distributed with this
# file, You can obtain one at https://mozilla.org/MPL/2.0/.
"""Tests for build.sh on a stand-in tree, with gn, ninja and the test runner replaced: what it asks
GN and ninja for, with and without a release."""

import os
import shutil
import stat
import subprocess
import tempfile
import unittest

ANDROID = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
REPO = os.path.dirname(ANDROID)


def write(path, text, executable=False):
    os.makedirs(os.path.dirname(path), exist_ok=True)
    with open(path, "w") as f:
        f.write(text)
    if executable:
        os.chmod(path, os.stat(path).st_mode | stat.S_IEXEC)


class BuildShTest(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.mkdtemp(prefix="lb-android-build-")
        self.addCleanup(shutil.rmtree, self.tmp)
        repo = self.repo = os.path.join(self.tmp, "repo")
        for rel in ("android/scripts/build.sh", "android/scripts/version_code.py",
                    "android/args/android.gn", "chromium/scripts/lib.sh"):
            os.makedirs(os.path.dirname(os.path.join(repo, rel)), exist_ok=True)
            shutil.copy2(os.path.join(REPO, rel), os.path.join(repo, rel))
        write(os.path.join(repo, "chromium/VERSIONS"), "CHROMIUM_VERSION=158.0.8127.107\n")
        os.makedirs(os.path.join(repo, "chromium/lb"))
        os.makedirs(os.path.join(repo, "core/lb-core"))
        src = self.src = os.path.join(repo, "android/build/src")
        write(os.path.join(src, "chrome/VERSION"), "MAJOR=158\nMINOR=0\nBUILD=8127\nPATCH=107\n")
        os.symlink(os.path.join(repo, "chromium/lb"), os.path.join(src, "lb"))
        os.symlink(os.path.join(repo, "core/lb-core"), os.path.join(src, "lb_core"))
        self.log = os.path.join(self.tmp, "log")
        write(os.path.join(repo, "android/third_party/depot_tools/gn"),
              f'#!/bin/sh\necho "gn $*" >> {self.log}\n', executable=True)
        write(os.path.join(src, "third_party/ninja/ninja"),
              f'#!/bin/sh\necho "ninja $*" >> {self.log}\n', executable=True)
        # check_apk.py, which reads the APK with the tree's aapt2: logged, and failing on request.
        write(os.path.join(repo, "android/scripts/check_apk.py"),
              "import os, sys\n"
              f"open({self.log!r}, 'a').write('check_apk ' + ' '.join(sys.argv[1:]) + '\\n')\n"
              f"sys.exit(1 if os.path.exists({os.path.join(self.tmp, 'apk-fails')!r}) else 0)\n")
        for cpu in ("arm64", "x64"):
            write(os.path.join(src, f"out/{cpu}/bin/run_lb_junit_tests"),
                  f'#!/bin/sh\necho "junit" >> {self.log}\n', executable=True)

    def build(self, cpu="arm64", release=None):
        env = {k: v for k, v in os.environ.items()
               if k not in ("LB_RELEASE", "LB_CC_WRAPPER", "LB_NINJA_FLAGS", "CI")}
        if release:
            env["LB_RELEASE"] = release
        return subprocess.run(["bash", os.path.join(self.repo, "android/scripts/build.sh"), cpu],
                              env=env, capture_output=True, text=True)

    def args(self, cpu):
        with open(os.path.join(self.src, f"out/{cpu}/args.gn")) as f:
            return f.read()

    def logged(self):
        with open(self.log) as f:
            return f.read().splitlines()

    def test_a_build_without_a_release(self):
        result = self.build()
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(self.logged(), ["gn gen out/arm64 --fail-on-unused-args",
                                         "ninja -C out/arm64 chrome_public_apk lb_junit_tests",
                                         f"check_apk {self.src} {self.src}/out/arm64/apks/ChromePublic.apk",
                                         "junit"])
        self.assertNotIn("android_override_version_code", self.args("arm64"))
        self.assertNotIn("lb_release_revision", self.args("arm64"))
        self.assertNotIn("ChromePublic.aab", result.stdout)

    def test_a_release_gets_its_version_code_and_the_bundle(self):
        for cpu, code in (("arm64", "812710724"), ("x64", "812710729")):
            result = self.build(cpu, release="158.0.8127.107-3")
            self.assertEqual(result.returncode, 0, result.stderr)
            args = self.args(cpu)
            self.assertIn("lb_release_revision = 3\n", args)
            self.assertIn(f'android_override_version_code = "{code}"\n', args)
            self.assertIn(f"ninja -C out/{cpu} chrome_public_apk lb_junit_tests chrome_public_bundle",
                          self.logged())
            self.assertIn(f"ChromePublic.aab (version code {code})", result.stdout)

    def test_an_apk_that_fails_its_check_stops_the_build(self):
        open(os.path.join(self.tmp, "apk-fails"), "w").close()
        result = self.build()
        self.assertNotEqual(result.returncode, 0)
        self.assertNotIn("junit", self.logged())

    def test_a_release_past_revision_10_stops(self):
        result = self.build(release="158.0.8127.107-11")
        self.assertNotEqual(result.returncode, 0)
        self.assertFalse(os.path.exists(self.log))

    def test_a_release_on_another_chromium_version_stops(self):
        result = self.build(release="158.0.8127.88-1")
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("is not on this tree's Chromium version", result.stderr)
        self.assertFalse(os.path.exists(self.log))


if __name__ == "__main__":
    unittest.main()
