# This Source Code Form is subject to the terms of the Mozilla Public
# License, v. 2.0. If a copy of the MPL was not distributed with this
# file, You can obtain one at https://mozilla.org/MPL/2.0/.
"""The stages of .gitlab-ci.yml after the builds, and the jobs in each: a release tag's jobs are
named <platform>-<cpu>-<step> (android-play, which releases every CPU's build, has no CPU), and our
own services deploy in a stage of their own:
python3 -I -m unittest discover -s desktop/scripts"""

import os
import re
import unittest

REPO = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))


def jobs(ci):
    """Top-level keys of a GitLab CI file, each with the text of its block."""
    parts = re.split(r"(?m)^([.\w-]+):(?:[ \t]+#.*)?\n", ci)
    return dict(zip(parts[1::2], parts[2::2]))


def changes(block):
    """The paths the `changes: [...]` in a job's block (or its rules) watches."""
    return [p.strip() for p in re.search(r"changes: \[([^\]]*)\]", block).group(1).split(",")]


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
                    "stores": ["android-arm64-internal", "android-x64-internal", "android-play"],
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

    def test_only_the_release_bots_jobs_get_its_token(self):
        # The infrastructure repository gives LB_BOT_TOKEN, which can push a release tag, to the
        # jobs of this environment only. Its name, its template's and those of the two jobs that
        # extend it are on these lines and no others, so no job takes it from them in another way
        # (extends as a list, !reference).
        code = re.sub(r"(?m)(^|[ \t]+)#.*$", "", self.ci)
        names = r"(?<![\w.-])(release-bot(?!\.sh)|\.bot|upstream-watch|auto-tag)(?![\w-])"
        lines = [line for line in code.split("\n") if re.search(names, line)]
        self.assertEqual(lines, [
            ".bot:",
            "    name: release-bot",
            "upstream-watch:",
            "  extends: .bot",
            '    - if: $CI_PIPELINE_SOURCE == "schedule" && $LB_SCHEDULE == "upstream-watch"',
            "auto-tag:",
            "  extends: .bot"])
        # Nor under a name put together from variables, or from elsewhere: every environment is
        # named here in full, and nothing is merged in, included or run in a child pipeline.
        names = re.findall(r"(?m)^  environment:\n    name: (.+)$", code)
        self.assertEqual(names, ["release-bot", "sync-store/dev", "sync-store/prod"])
        self.assertEqual(len(re.findall(r"environment[\"']?\s*:", code)), len(names))
        self.assertNotRegex(code, r"<<|\b(include|trigger)[\"']?\s*:")
        self.assertRegex(self.jobs[".bot"],
                         r"(?m)^  environment:\n    name: release-bot\n    action: access$")
        bots = ["upstream-watch", "auto-tag"]
        for job in bots:
            # Its own environment would replace the template's.
            self.assertNotRegex(self.jobs[job], r"(?m)^  environment:", job)
        runs = [job for job, block in self.jobs.items()
                if re.search(r"(?m)^    - .*release-bot\.sh (bump|tag)$", block)]
        self.assertEqual(runs, bots)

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
