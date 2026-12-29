# This Source Code Form is subject to the terms of the Mozilla Public
# License, v. 2.0. If a copy of the MPL was not distributed with this
# file, You can obtain one at https://mozilla.org/MPL/2.0/.
"""Tests for build.sh on a stand-in tree, with gn, ninja and the test runner replaced: what it asks
GN and ninja for, with and without a release."""

import os
import re
import shutil
import stat
import subprocess
import tempfile
import unittest

ANDROID = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
REPO = os.path.dirname(ANDROID)


# Args lib.sh's write_gn_args writes that Chromium's //build declares.
CHROMIUM_BUILD_ARGS = {"target_cpu", "cc_wrapper", "use_clang_modules"}


def declared_lb_args():
    """The args chromium/lb's build files declare in their declare_args() blocks."""
    names = set()
    for root, _, files in os.walk(os.path.join(REPO, "chromium/lb")):
        for name in files:
            if name.endswith((".gn", ".gni")):
                with open(os.path.join(root, name)) as f:
                    for block in re.findall(r"^\s*declare_args\(\) \{\n(.*?)^\s*\}", f.read(),
                                            re.M | re.S):
                        names.update(re.findall(r"^\s*(\w+) = ", block, re.M))
    return names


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
                    "android/scripts/junit_failures.py", "android/args/android.gn",
                    "chromium/scripts/lib.sh"):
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
        # check_apk.py, which reads the APK and the bundle with the tree's tools: logged, and failing on request.
        write(os.path.join(repo, "android/scripts/check_apk.py"),
              "import os, sys\n"
              f"open({self.log!r}, 'a').write('check_apk ' + ' '.join(sys.argv[1:]) + '\\n')\n"
              f"sys.exit(1 if os.path.exists({os.path.join(self.tmp, 'apk-fails')!r}) else 0)\n")
        # The tests' runner: logged, with a raw log of one passing and one failing test, and
        # failing on request.
        raw = os.path.join(self.tmp, "raw_logs.txt")
        write(raw, "[ RUN      ] lb.PassingTest.passes\nnoise of a passing test\n"
                   "[       OK ] lb.PassingTest.passes (1 ms)\n"
                   "[ RUN      ] lb.FailingTest.fails\nexpected:<1> but was:<2>\n"
                   "[  FAILED  ] lb.FailingTest.fails (2 ms)\n")
        fails = os.path.join(self.tmp, "junit-fails")
        for cpu in ("arm64", "x64"):
            write(os.path.join(src, f"out/{cpu}/bin/run_lb_junit_tests"),
                  f'#!/bin/sh\necho "junit $*" >> {self.log}\n'
                  f'echo "C Main  RAW LOGS: file://{raw}"\n'
                  f'[ -e {fails} ] && exit 1\nexit 0\n', executable=True)

    KEY = "AIzaTest_key-123"

    def build(self, cpu="arm64", release=None, key=KEY):
        env = {k: v for k, v in os.environ.items()
               if k not in ("LB_RELEASE", "LB_CC_WRAPPER", "LB_NINJA_FLAGS", "CI",
                            "LB_GOOGLE_API_KEY")}
        if release:
            env["LB_RELEASE"] = release
        if key is not None:
            env["LB_GOOGLE_API_KEY"] = key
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
                                         "junit -q"])
        self.assertNotIn("lb_android_version_code", self.args("arm64"))
        self.assertNotIn("lb_release_revision", self.args("arm64"))
        self.assertNotIn("ChromePublic.aab", result.stdout)

    def test_a_release_gets_its_version_code_and_the_bundle(self):
        for cpu, code in (("arm64", "812710724"), ("x64", "812710729")):
            result = self.build(cpu, release="158.0.8127.107-3")
            self.assertEqual(result.returncode, 0, result.stderr)
            args = self.args(cpu)
            self.assertIn("lb_release_revision = 3\n", args)
            self.assertIn(f'lb_android_version_code = "{code}"\n', args)
            self.assertIn(f"ninja -C out/{cpu} chrome_public_apk lb_junit_tests chrome_public_bundle",
                          self.logged())
            self.assertIn(f"ChromePublic.aab (version code {code})", result.stdout)
            # Google Play's bundle is checked too, not only the APK.
            apks = f"{self.src}/out/{cpu}/apks"
            self.assertIn(f"check_apk {self.src} {apks}/ChromePublic.apk {apks}/ChromePublic.aab",
                          self.logged())

    # Safe Browsing's threat lists need the key (android/patches/safe-browsing-local-database.patch);
    # the log shows only that it is set.
    def test_a_release_gets_the_safe_browsing_key(self):
        result = self.build(release="158.0.8127.107-3")
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn(f'google_api_key = "{self.KEY}"\n', self.args("arm64"))
        self.assertNotIn('google_api_key = ""', self.args("arm64"))
        self.assertNotIn(self.KEY, result.stdout + result.stderr)

    def test_a_release_without_the_key_stops(self):
        result = self.build(release="158.0.8127.107-3", key=None)
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("needs LB_GOOGLE_API_KEY", result.stderr)
        self.assertEqual(self.logged() if os.path.exists(self.log) else [], [])
        # It stops before anything starts: no args written, so no sccache server either.
        self.assertFalse(os.path.exists(os.path.join(self.src, "out/arm64/args.gn")))

    def test_a_build_without_a_release_has_no_key(self):
        result = self.build()
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn('google_api_key = ""\n', self.args("arm64"))
        self.assertNotIn(self.KEY, self.args("arm64"))

    def test_every_arg_a_release_writes_is_declared(self):
        # GN stops at an arg no declare_args() has ("Build argument has no effect"), and only a
        # real tree shows it: ours are declared in chromium/lb, Chromium's come from the arg file
        # or are the few its //build declares.
        self.build("arm64", release="158.0.8127.107-3")
        written = set(re.findall(r"^(\w+) = ", self.args("arm64"), re.M))
        with open(os.path.join(REPO, "android/args/android.gn")) as f:
            from_arg_file = set(re.findall(r"^(\w+) = ", f.read(), re.M))
        self.assertEqual(written - from_arg_file - CHROMIUM_BUILD_ARGS - declared_lb_args(), set())

    def test_the_build_has_the_codecs_streaming_sites_use(self):
        # Chromium builds H.264/AAC, HEVC and HLS only into Chrome-branded builds; without them most
        # streams, DRM ones included, don't play. The release writes them as desktop's arg file does.
        self.build("arm64", release="158.0.8127.107-3")
        args = self.args("arm64")
        self.assertIn("proprietary_codecs = true\n", args)
        self.assertIn('ffmpeg_branding = "Chrome"\n', args)

    def test_an_apk_that_fails_its_check_stops_the_build(self):
        open(os.path.join(self.tmp, "apk-fails"), "w").close()
        result = self.build()
        self.assertNotEqual(result.returncode, 0)
        self.assertNotIn("junit", self.logged())

    def test_failing_tests_show_only_their_own_output(self):
        # Quiet tests keep CI's job log under its limit; a failure still shows what failed.
        open(os.path.join(self.tmp, "junit-fails"), "w").close()
        result = self.build()
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("[ RUN      ] lb.FailingTest.fails\nexpected:<1> but was:<2>\n"
                      "[  FAILED  ] lb.FailingTest.fails", result.stdout)
        self.assertNotIn("noise of a passing test", result.stdout)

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
