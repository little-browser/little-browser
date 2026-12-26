# This Source Code Form is subject to the terms of the Mozilla Public
# License, v. 2.0. If a copy of the MPL was not distributed with this
# file, You can obtain one at https://mozilla.org/MPL/2.0/.
"""The patch checks in .gitlab-ci.yml: patch-check (the desktop platforms) and android-patch-check
run on merge requests and on pushes to main that touch the patches (pushes only: a scheduled or
hand-started pipeline has no push to compare the paths with, and GitLab would run them every
time), and the desktop one fetches every platform, then checks them all in one run of
check_patches.py, whatever a fetch did:
python3 -I -m unittest discover -s desktop/scripts"""

import os
import re
import unittest

from test_ci_stages import changes, jobs

REPO = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
CHECKS = ("patch-check", "android-patch-check")


class PatchCheckCiTest(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        with open(os.path.join(REPO, ".gitlab-ci.yml")) as f:
            cls.jobs = jobs(f.read())

    def rules(self, job):
        """The text of the job's own `rules:`."""
        return re.search(r"(?ms)^  rules:\n(.*?)^  \w", self.jobs[job]).group(1)

    def test_a_check_runs_on_merge_requests_and_pushes_to_main_that_touch_its_patches(self):
        for job in CHECKS:
            with self.subTest(job=job):
                rules = self.rules(job)
                self.assertEqual(rules.count("\n    - "), 0, rules)    # one rule: the `changes:` cover both
                self.assertTrue(rules.startswith(
                    '    - if: $CI_PIPELINE_SOURCE == "merge_request_event" || '
                    '($CI_PIPELINE_SOURCE == "push" && $CI_COMMIT_BRANCH == $CI_DEFAULT_BRANCH)\n'
                    '      changes: ['), rules)

    def test_a_push_to_main_gets_a_pipeline(self):
        # workflow's own rule for the default branch, and nothing under it that stops the
        # pipeline: the checks above run in it.
        rule = re.search(r"(?m)^    - if: \$CI_COMMIT_BRANCH == \$CI_DEFAULT_BRANCH\n"
                         r"((?:      .*\n)*)", self.jobs["workflow"])
        self.assertTrue(rule, self.jobs["workflow"])
        self.assertNotIn("when: never", rule.group(1))

    def test_each_check_watches_what_it_checks_and_runs(self):
        shared = ["chromium/VERSIONS", "chromium/patches/**/*", "chromium/scripts/lib.sh"]
        for path in shared + ["desktop/patches/**/*", "desktop/platforms/**/*", "desktop/carried/**/*",
                              "chromium/scripts/check_patches.py", "desktop/scripts/fetch.sh"]:
            self.assertIn(path, changes(self.rules("patch-check")))
        for path in shared + ["android/patches/**/*", "android/scripts/fetch.sh"]:
            self.assertIn(path, changes(self.rules("android-patch-check")))

    def test_the_desktop_check_fetches_each_platform_then_checks_them_all_whatever_a_fetch_did(self):
        script = self.jobs["patch-check"].split("  script:\n", 1)[1]
        # One platform's fetch failing (its repo's patch rejected, say) doesn't hide what the
        # others have: every fetch runs, the checker runs after them, and the job fails at the end.
        loop = re.search(r'(?ms)^      failed=0\n'
                         r'      for entry in desktop/platforms/\*\.sh; do\n'
                         r'        desktop/scripts/fetch\.sh --patches-only --platform '
                         r'"\$\(basename "\$entry" \.sh\)" \|\| failed=1\n'
                         r'        rm -rf desktop/build/src\n'
                         r'      done\n'
                         r'(?:      #.*\n)*'
                         r'      chromium/scripts/check_patches\.py \|\| failed=1\n'
                         r'      exit "\$failed"\n', script)
        self.assertTrue(loop, script)
        # No --platform: check_patches.py takes every entry itself, tagged patches included.
        self.assertNotIn("check_patches.py --platform", script)
        self.assertEqual(script.count("check_patches.py"), 1, script)


if __name__ == "__main__":
    unittest.main()
