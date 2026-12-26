# This Source Code Form is subject to the terms of the Mozilla Public
# License, v. 2.0. If a copy of the MPL was not distributed with this
# file, You can obtain one at https://mozilla.org/MPL/2.0/.
"""Tests for signing a build made on another Mac: pack-macos-build.sh packs the app, its args.gn
and the tree's entitlements on the Mac that built it, and package-macos.sh --input packages that
tarball on another, without that Mac's build or fetched platform repo.

The build is a folder standing in for the app, with a symbolic link as its framework has, and a
stand-in lipo names the architecture it is built for. package-macos.sh runs ad-hoc (no --release)
until it has read the build's version and found its entitlements and the Widevine CDM's helper:
past them, it warns that there is no update key."""

import os
import shutil
import stat
import subprocess
import tempfile
import unittest

SCRIPTS = os.path.dirname(os.path.abspath(__file__))
REPO = os.path.dirname(os.path.dirname(SCRIPTS))
MACHINES = {"arm64": "arm64", "x64": "x86_64"}  # lipo's names for our architectures
# Where package-macos.sh gets to once it has the build's version, entitlements and CDM helper.
PAST_THE_INPUT = "no update signing key"
CDM_HELPER = "Helpers/Little Browser Helper (Plugin).app"
CDM_ENTITLEMENTS = "desktop/entitlements/helper-plugin-entitlements.plist"


class PackTest(unittest.TestCase):
    """A repository with both scripts, lib.sh, VERSIONS and the macOS platform entry where they
    live, and a build for the architecture this machine isn't, as build.sh makes one."""

    def setUp(self):
        self.repo = tempfile.mkdtemp(prefix="lb-pack-macos-")
        self.addCleanup(shutil.rmtree, self.repo)
        for rel in ("desktop/scripts/package-macos.sh", "desktop/scripts/pack-macos-build.sh",
                    "desktop/platforms/mac.sh", "chromium/scripts/lib.sh"):
            os.makedirs(os.path.dirname(os.path.join(self.repo, rel)), exist_ok=True)
            shutil.copy2(os.path.join(REPO, rel), os.path.join(self.repo, rel))
        with open(os.path.join(self.repo, "chromium/VERSIONS"), "w") as f:
            f.write("CHROMIUM_VERSION=1.2.3.4\n")
        self.bin = os.path.join(self.repo, "bin")
        os.makedirs(self.bin)
        lipo = os.path.join(self.bin, "lipo")
        with open(lipo, "w") as f:
            f.write('#!/bin/sh\necho "$LB_TEST_MACHINE"\n')
        os.chmod(lipo, os.stat(lipo).st_mode | stat.S_IXUSR)
        host = {"x86_64": "x64", "amd64": "x64", "arm64": "arm64", "aarch64": "arm64"}[os.uname().machine]
        self.arch = "x64" if host == "arm64" else "arm64"
        self.out = os.path.join(self.repo, f"desktop/build/src/out/Default-{self.arch}")
        self.app = os.path.join(self.out, "Little Browser.app")
        framework = os.path.join(self.app, "Contents/Frameworks/Little Browser Framework.framework")
        os.makedirs(os.path.join(framework, "Versions/A", CDM_HELPER))
        os.symlink("A", os.path.join(framework, "Versions/Current"))
        os.symlink("Versions/Current/Helpers", os.path.join(framework, "Helpers"))
        os.makedirs(os.path.join(self.app, "Contents/MacOS"))
        with open(os.path.join(self.app, "Contents/MacOS/Little Browser"), "w") as f:
            f.write("binary\n")
        self.ent = os.path.join(self.repo, "desktop/third_party/ungoogled-chromium-macos/entitlements")
        os.makedirs(self.ent)
        with open(os.path.join(self.ent, "app-entitlements.plist"), "w") as f:
            f.write("<plist/>\n")
        # The CDM helper's entitlements are the packaging Mac's checkout's, not the tarball's.
        os.makedirs(os.path.join(self.repo, os.path.dirname(CDM_ENTITLEMENTS)))
        shutil.copy2(os.path.join(REPO, CDM_ENTITLEMENTS), os.path.join(self.repo, CDM_ENTITLEMENTS))
        self.args_gn(3)
        self.tarball = os.path.join(self.repo, "desktop/build/LittleBrowser-macos-unsigned.tar.gz")
        self.input = os.path.join(self.repo, f"desktop/build/package-input-{self.arch}")

    def args_gn(self, revision):
        with open(os.path.join(self.out, "args.gn"), "w") as f:
            f.write(f"is_official_build = true\nlb_release_revision = {revision}\n")

    def run_script(self, name, *args, machine=None):
        env = {k: v for k, v in os.environ.items() if k not in ("CI", "LB_UPDATE_KEY_FILE")}
        env["LB_USER_SESSION"] = "1"  # never re-run itself in another launchd session
        env["PATH"] = f"{self.bin}:{env['PATH']}"
        env["LB_TEST_MACHINE"] = MACHINES[machine or self.arch]
        return subprocess.run(["bash", os.path.join(self.repo, "desktop/scripts", name), *args],
                              capture_output=True, text=True, env=env)

    def pack(self):
        return self.run_script("pack-macos-build.sh", self.arch, self.tarball)

    def package(self, *args, machine=None):
        return self.run_script("package-macos.sh", "--arch", self.arch, "--input", self.tarball,
                               *args, machine=machine)

    def forget_the_build(self):
        """The packaging Mac has neither the build nor the fetched platform repo."""
        shutil.rmtree(os.path.join(self.repo, "desktop/build/src"))
        shutil.rmtree(os.path.join(self.repo, "desktop/third_party"))

    def test_packed_on_one_mac_packaged_on_another(self):
        result = self.pack()
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn(f"packed {self.out} for signing elsewhere: {self.tarball}", result.stdout)
        self.forget_the_build()
        result = self.package("1.2.3.4-3")
        self.assertIn(PAST_THE_INPUT, result.stderr)
        self.assertNotIn("the build is for revision", result.stderr)
        self.assertNotIn("no entitlements", result.stderr)
        app = os.path.join(self.input, "Little Browser.app")
        current = os.path.join(app, "Contents/Frameworks/Little Browser Framework.framework/Versions/Current")
        self.assertTrue(os.path.islink(current))
        self.assertEqual(os.readlink(current), "A")
        self.assertTrue(os.path.isdir(os.path.join(current, CDM_HELPER)))
        self.assertTrue(os.path.isfile(os.path.join(self.input, "args.gn")))
        self.assertTrue(os.path.isfile(os.path.join(self.input, "entitlements/app-entitlements.plist")))

    # The release revision comes from the packed args.gn, not the packaging Mac's own build.
    def test_the_packed_build_is_checked(self):
        self.args_gn(2)
        self.pack()
        self.forget_the_build()
        result = self.package("--release", "1.2.3.4-3")
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("the build is for revision 2", result.stderr)

    def test_the_packed_build_is_for_its_architecture(self):
        self.pack()
        other = "arm64" if self.arch == "x64" else "x64"
        result = self.package("1.2.3.4-3", machine=other)
        self.assertNotEqual(result.returncode, 0)
        self.assertIn(f"is built for {MACHINES[other]}, not {self.arch}", result.stderr)

    # An earlier run's files don't survive into this one's input.
    def test_the_input_folder_is_emptied_first(self):
        self.pack()
        os.makedirs(self.input)
        stale = os.path.join(self.input, "stale")
        open(stale, "w").close()
        self.package("1.2.3.4-3")
        self.assertFalse(os.path.exists(stale))

    def test_no_tarball(self):
        result = self.package("1.2.3.4-3")
        self.assertNotEqual(result.returncode, 0)
        self.assertIn(f"no build to package at {self.tarball}", result.stderr)

    def test_a_tarball_that_isnt_one(self):
        os.makedirs(os.path.dirname(self.tarball), exist_ok=True)
        with open(self.tarball, "w") as f:
            f.write("not a tarball\n")
        result = self.package("1.2.3.4-3")
        self.assertNotEqual(result.returncode, 0)
        self.assertIn(f"can't unpack {self.tarball}", result.stderr)

    def test_pack_needs_the_build_its_args_and_entitlements(self):
        for missing, message in ((self.ent, "no entitlements in"),
                                 (os.path.join(self.out, "args.gn"), "no args.gn in"),
                                 (self.app, "no release build at")):
            if os.path.isdir(missing):
                shutil.rmtree(missing)
            else:
                os.remove(missing)
            result = self.pack()
            self.assertNotEqual(result.returncode, 0, missing)
            self.assertIn(message, result.stderr, missing)
            self.assertFalse(os.path.exists(self.tarball), missing)


if __name__ == "__main__":
    unittest.main()
