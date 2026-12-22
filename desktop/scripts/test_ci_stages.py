# This Source Code Form is subject to the terms of the Mozilla Public
# License, v. 2.0. If a copy of the MPL was not distributed with this
# file, You can obtain one at https://mozilla.org/MPL/2.0/.
"""The stages of .gitlab-ci.yml after the builds, and the jobs in each: a release tag's jobs are
named <platform>-<cpu>-<step>, and our own services deploy in a stage of their own:
python3 -I -m unittest discover -s desktop/scripts"""

import os
import re
import unittest

REPO = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))


def jobs(ci):
    """Top-level keys of a GitLab CI file, each with the text of its block."""
    parts = re.split(r"(?m)^([.\w-]+):\n", ci)
    return dict(zip(parts[1::2], parts[2::2]))


class CiStagesTest(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        with open(os.path.join(REPO, ".gitlab-ci.yml")) as f:
            cls.ci = f.read()
        cls.jobs = jobs(cls.ci)

    def stage(self, job):
        """The job's stage, its own or the one of the template it extends."""
        while True:
            block = self.jobs[job]
            own = re.search(r"(?m)^  stage: (\S+)$", block)
            if own:
                return own.group(1)
            parent = re.search(r"(?m)^  extends: (\S+)", block)
            if not parent:
                return None              # workflow and the like
            job = parent.group(1)

    def test_the_stages(self):
        self.assertIn("\nstages: [check, provision, build, package, publish, release, stores, deploy]\n",
                      self.ci)

    def test_each_jobs_stage(self):
        expected = {"publish": ["macos-arm64-publish", "macos-x64-publish",
                                "android-arm64-publish", "android-x64-publish"],
                    "release": ["macos-arm64-release", "macos-x64-release", "android-arm64-release",
                                "android-x64-release", "macos-arm64-homebrew", "macos-x64-homebrew"],
                    "stores": ["android-arm64-internal", "android-x64-internal",
                               "android-arm64-play", "android-x64-play"],
                    "deploy": ["site", "download-stats", "sync-store-dev", "sync-store-e2e",
                               "sync-store-prod"]}
        for stage, names in expected.items():
            for job in names:
                self.assertEqual(self.stage(job), stage, job)
        # Nothing else is in these stages.
        listed = {job for names in expected.values() for job in names}
        for job in self.jobs:
            if not job.startswith(".") and job not in listed:
                self.assertNotIn(self.stage(job), expected, job)

    def test_a_newer_push_never_cancels_mains_pipeline(self):
        # auto-tag runs only in the pipeline of the push that moves the pins: no later one tags it.
        # The first rule that matches a push to main is the one that counts.
        rules = re.split(r"(?m)^    - if: ", self.jobs["workflow"])[1:]
        main = [r for r in rules if not re.search(r"(?m)^      when: never", r)
                and re.match(r"\$CI_COMMIT_BRANCH\b", r)]
        self.assertTrue(main[0].startswith("$CI_COMMIT_BRANCH == $CI_DEFAULT_BRANCH\n"), main[0])
        self.assertRegex(main[0], r"(?m)^      auto_cancel: \{on_new_commit: none\}(?: +#.*)?$")

    def test_per_build_jobs_name_the_build_first(self):
        steps = ("publish", "play", "release", "homebrew", "internal", "package")
        for job in self.jobs:
            for step in steps:
                self.assertFalse(re.match(rf"{step}-(macos|android|linux|ios)-", job), job)


if __name__ == "__main__":
    unittest.main()
