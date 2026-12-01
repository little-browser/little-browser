# This Source Code Form is subject to the terms of the Mozilla Public
# License, v. 2.0. If a copy of the MPL was not distributed with this
# file, You can obtain one at https://mozilla.org/MPL/2.0/.
"""Tests for upstream.sh: the release is ungoogled-chromium's newest tag; each desktop platform
pins its newest tag for it, or for an older release while its repo hasn't tagged it (no platform
waits for another); a newer platform tag alone is an update; and --write deletes the carried copies
of a platform that has caught up. The tags come from files (LB_UPSTREAM_TAGS), VERSIONS from a copy
(LB_VERSIONS) and the carried folder is a temporary one (LB_CARRIED)."""

import os
import shutil
import subprocess
import tempfile
import unittest

SCRIPTS = os.path.dirname(os.path.abspath(__file__))

PINS = """# a comment
CHROMIUM_VERSION=157.0.1.2
UNGOOGLED_TAG=157.0.1.2-1
UNGOOGLED_MACOS_TAG=157.0.1.2-1.1
UNGOOGLED_LINUX_TAG=157.0.1.2-1
"""


class UpstreamTest(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.mkdtemp(prefix="lb-upstream-")
        self.addCleanup(shutil.rmtree, self.tmp)
        self.versions = os.path.join(self.tmp, "VERSIONS")
        with open(self.versions, "w") as f:
            f.write(PINS)
        self.carried = os.path.join(self.tmp, "carried")

    def run_with(self, ug, mac, linux, *args):
        for name, tags in (("ungoogled-chromium", ug), ("ungoogled-chromium-macos", mac),
                           ("ungoogled-chromium-portablelinux", linux)):
            with open(os.path.join(self.tmp, name), "w") as f:
                f.write("".join(t + "\n" for t in tags))
        env = dict(os.environ, LB_UPSTREAM_TAGS=self.tmp, LB_VERSIONS=self.versions,
                   LB_CARRIED=self.carried)
        return subprocess.run(["bash", os.path.join(SCRIPTS, "upstream.sh"), *args], env=env,
                              capture_output=True, text=True)

    def pins(self):
        with open(self.versions) as f:
            return dict(line.split("=", 1) for line in f.read().splitlines()
                        if "=" in line and not line.startswith("#"))

    def test_up_to_date(self):
        result = self.run_with(["157.0.1.2-1"], ["157.0.1.2-1.1"], ["157.0.1.2-1"])
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn("up to date", result.stdout)

    def test_a_platform_that_has_not_tagged_it_keeps_its_older_tag(self):
        # Linux has 158; macOS hasn't tagged it yet: 158 is the release, macOS stays on 157's tag
        # (its patches that no longer apply are carried) and nobody waits.
        result = self.run_with(["157.0.1.2-1", "158.0.1.2-1"], ["157.0.1.2-1.1"],
                               ["157.0.1.2-1", "158.0.1.2-1"], "--write")
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn("update available: Chromium 158.0.1.2", result.stdout)
        self.assertIn("macOS's repo hasn't tagged 158.0.1.2-1 yet", result.stdout)
        self.assertNotIn("Linux's repo hasn't", result.stdout)
        self.assertEqual(self.pins(), {
            "CHROMIUM_VERSION": "158.0.1.2", "UNGOOGLED_TAG": "158.0.1.2-1",
            "UNGOOGLED_MACOS_TAG": "157.0.1.2-1.1", "UNGOOGLED_LINUX_TAG": "158.0.1.2-1"})

    def test_a_platform_catching_up_is_an_update_and_drops_its_carried_patches(self):
        with open(self.versions, "w") as f:
            f.write("CHROMIUM_VERSION=158.0.1.2\nUNGOOGLED_TAG=158.0.1.2-1\n"
                    "UNGOOGLED_MACOS_TAG=157.0.1.2-1.1\nUNGOOGLED_LINUX_TAG=158.0.1.2-1\n")
        for platform in ("mac", "linux"):
            os.makedirs(os.path.join(self.carried, platform, "patches"))
        result = self.run_with(["158.0.1.2-1"], ["157.0.1.2-1.1", "158.0.1.2-1.1"], ["158.0.1.2-1"],
                               "--write")
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn("update available", result.stdout)
        self.assertEqual(self.pins()["UNGOOGLED_MACOS_TAG"], "158.0.1.2-1.1")
        self.assertFalse(os.path.exists(os.path.join(self.carried, "mac")))
        self.assertIn(f"deleted {self.carried}/mac", result.stdout)
        # Linux was on the release already: only a stale copy would be there, and it goes too.
        self.assertFalse(os.path.exists(os.path.join(self.carried, "linux")))

    def test_a_platform_still_behind_keeps_its_carried_patches(self):
        os.makedirs(os.path.join(self.carried, "mac", "patches"))
        result = self.run_with(["157.0.1.2-1", "158.0.1.2-1"], ["157.0.1.2-1.1"], ["158.0.1.2-1"],
                               "--write")
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertTrue(os.path.isdir(os.path.join(self.carried, "mac", "patches")))

    def test_without_write_nothing_is_deleted(self):
        os.makedirs(os.path.join(self.carried, "mac"))
        self.run_with(["157.0.1.2-1", "158.0.1.2-1"], ["158.0.1.2-1.1"], ["158.0.1.2-1"])
        self.assertTrue(os.path.isdir(os.path.join(self.carried, "mac")))

    def test_a_platform_tag_for_a_newer_release_isnt_taken(self):
        # Only ungoogled-chromium's own tags make the release.
        result = self.run_with(["157.0.1.2-1"], ["157.0.1.2-1.1", "158.0.1.2-1.1"],
                               ["157.0.1.2-1", "158.0.1.2-1"])
        self.assertIn("up to date", result.stdout)

    def test_writes_every_pin_once_both_have_tagged(self):
        result = self.run_with(["157.0.1.2-1", "158.0.1.2-1"],
                               ["157.0.1.2-1.1", "158.0.1.2-1.1", "158.0.1.2-1.2"],
                               ["157.0.1.2-1", "158.0.1.2-1"], "--write")
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn("update available: Chromium 158.0.1.2", result.stdout)
        self.assertEqual(self.pins(), {
            "CHROMIUM_VERSION": "158.0.1.2", "UNGOOGLED_TAG": "158.0.1.2-1",
            "UNGOOGLED_MACOS_TAG": "158.0.1.2-1.2", "UNGOOGLED_LINUX_TAG": "158.0.1.2-1"})
        with open(self.versions) as f:
            self.assertTrue(f.read().startswith("# a comment\n"))

    def test_a_platform_revision_alone_is_an_update(self):
        result = self.run_with(["157.0.1.2-1"], ["157.0.1.2-1.1"], ["157.0.1.2-1", "157.0.1.2-1.1"],
                               "--write")
        self.assertIn("update available", result.stdout)
        self.assertEqual(self.pins()["UNGOOGLED_LINUX_TAG"], "157.0.1.2-1.1")
        self.assertEqual(self.pins()["UNGOOGLED_MACOS_TAG"], "157.0.1.2-1.1")

    def test_a_release_a_platform_skipped(self):
        # Linux skipped 158; both have 159: the update goes straight to 159.
        result = self.run_with(["157.0.1.2-1", "158.0.1.2-1", "159.0.1.2-1"],
                               ["157.0.1.2-1.1", "158.0.1.2-1.1", "159.0.1.2-1.1"],
                               ["157.0.1.2-1", "159.0.1.2-1"], "--write")
        self.assertIn("update available: Chromium 159.0.1.2", result.stdout)
        self.assertEqual(self.pins()["UNGOOGLED_TAG"], "159.0.1.2-1")

    def test_a_tag_of_another_release_doesnt_count(self):
        # 157.0.1.2-10 is not a revision of 157.0.1.2-1.
        result = self.run_with(["157.0.1.2-1"], ["157.0.1.2-1.1"], ["157.0.1.2-1", "157.0.1.2-10"])
        self.assertIn("up to date", result.stdout)

    def test_upstream_behind_the_pins_is_no_update(self):
        result = self.run_with(["156.0.1.2-1"], ["156.0.1.2-1.1"], ["156.0.1.2-1"], "--write")
        self.assertIn("up to date", result.stdout)
        self.assertEqual(self.pins()["UNGOOGLED_TAG"], "157.0.1.2-1")

    def test_a_long_tag_list_is_read_to_its_end(self):
        # Far more tags than a pipe holds: a reader that stops at the newest one would kill the
        # sort feeding it (SIGPIPE, exit 141 under pipefail) before anything is printed.
        old = [f"100.0.{n}.0-1" for n in range(20000)]
        result = self.run_with(old + ["158.0.1.2-1"], ["158.0.1.2-1.1"], ["158.0.1.2-1"])
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn("update available: Chromium 158.0.1.2", result.stdout)

    def test_tags_it_cant_list_are_an_error(self):
        result = self.run_with(["157.0.1.2-1"], [], ["157.0.1.2-1"])
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("could not list upstream tags", result.stderr)

    def test_a_missing_pin_is_an_update_with_the_other_tags_current(self):
        # A platform joining while the others are up to date.
        with open(self.versions, "w") as f:
            f.write(PINS.replace("UNGOOGLED_LINUX_TAG=157.0.1.2-1\n", ""))
        result = self.run_with(["157.0.1.2-1"], ["157.0.1.2-1.1"], ["157.0.1.2-1"], "--write")
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn("update available", result.stdout)
        self.assertEqual(self.pins()["UNGOOGLED_LINUX_TAG"], "157.0.1.2-1")

    def test_a_pin_the_file_doesnt_have_yet_is_added(self):
        # A platform joining: VERSIONS has no Linux line before its first bump.
        with open(self.versions, "w") as f:
            f.write(PINS.replace("UNGOOGLED_LINUX_TAG=157.0.1.2-1\n", ""))
        result = self.run_with(["157.0.1.2-1", "158.0.1.2-1"], ["158.0.1.2-1.1"], ["158.0.1.2-1"],
                               "--write")
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(self.pins(), {
            "CHROMIUM_VERSION": "158.0.1.2", "UNGOOGLED_TAG": "158.0.1.2-1",
            "UNGOOGLED_MACOS_TAG": "158.0.1.2-1.1", "UNGOOGLED_LINUX_TAG": "158.0.1.2-1"})
        # The scripts read it as they source it.
        out = subprocess.run(["bash", "-c", f'set -u; source "{self.versions}"; echo "$UNGOOGLED_LINUX_TAG"'],
                             capture_output=True, text=True, check=True)
        self.assertEqual(out.stdout.strip(), "158.0.1.2-1")


if __name__ == "__main__":
    unittest.main()
