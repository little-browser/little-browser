# This Source Code Form is subject to the terms of the Mozilla Public
# License, v. 2.0. If a copy of the MPL was not distributed with this
# file, You can obtain one at https://mozilla.org/MPL/2.0/.
"""The Homebrew jobs in .gitlab-ci.yml: one per macOS architecture, each after that architecture's
publish job, pointing the cask at that build (publish-homebrew.sh) with the tap's own role:
python3 -I -m unittest discover -s desktop/scripts"""

import os
import re
import unittest

SCRIPTS = os.path.dirname(os.path.abspath(__file__))
REPO = os.path.dirname(os.path.dirname(SCRIPTS))
PUBLISH = os.path.join(SCRIPTS, "publish-homebrew.sh")


def jobs(ci):
    """Top-level keys of a GitLab CI file, each with the text of its block."""
    parts = re.split(r"(?m)^([.\w-]+):\n", ci)
    return dict(zip(parts[1::2], parts[2::2]))


class HomebrewCiTest(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        with open(os.path.join(REPO, ".gitlab-ci.yml")) as f:
            cls.jobs = jobs(f.read())

    def test_a_job_per_macos_architecture_after_its_publish(self):
        homebrew = sorted(j for j in self.jobs if j.endswith("-homebrew"))
        self.assertEqual(homebrew, ["macos-arm64-homebrew", "macos-x64-homebrew"])
        for arch in ("arm64", "x64"):
            block = self.jobs["macos-%s-homebrew" % arch]
            self.assertRegex(block, r"(?m)^  extends: \.homebrew$")
            self.assertRegex(block, r"(?m)^  needs: \[macos-%s-publish\]$" % arch)
            self.assertRegex(block, r"(?m)^    LB_BUILD: macos-%s$" % arch)
            # The publish job it follows exists and publishes the same architecture.
            self.assertRegex(self.jobs["macos-%s-publish" % arch], r"(?m)^    LB_ARCH: %s$" % arch)

    def test_the_template_runs_the_script_on_release_tags_with_the_taps_role(self):
        block = self.jobs[".homebrew"]
        self.assertIn('    - desktop/scripts/publish-homebrew.sh "${CI_COMMIT_TAG#v}" "$LB_BUILD"',
                      block)
        self.assertIn("$CI_COMMIT_TAG =~", block)
        self.assertNotIn("when: manual", block)
        self.assertRegex(block, r"(?m)^  resource_group: homebrew-tap\b")
        self.assertIn('AWS_ROLE_ARN="${LB_HOMEBREW_ROLE_ARN:?}"', block)
        self.assertRegex(block, r"(?m)^    LB_AWS_ID_TOKEN:\n      aud: sts\.amazonaws\.com$")
        # What the script runs: python3, git and ssh (the image has the aws CLI).
        install = re.search(r"(?m)^    - yum install (.*)$", block).group(1).split()
        for package in ("python3", "git", "openssh-clients"):
            self.assertIn(package, install)

    def test_the_builds_are_ones_the_script_takes(self):
        with open(PUBLISH) as f:
            accepted = re.search(r"\^macos-\(([\w|]+)\)\$", f.read()).group(1).split("|")
        for job in ("macos-arm64-homebrew", "macos-x64-homebrew"):
            build = re.search(r"(?m)^    LB_BUILD: macos-(\S+)$", self.jobs[job]).group(1)
            self.assertIn(build, accepted, job)


if __name__ == "__main__":
    unittest.main()
