# This Source Code Form is subject to the terms of the Mozilla Public
# License, v. 2.0. If a copy of the MPL was not distributed with this
# file, You can obtain one at https://mozilla.org/MPL/2.0/.

"""The sync store's deploy jobs in .gitlab-ci.yml: protected branches deploy to the dev store and,
once its end-to-end test passed, to the prod store; sync-store-v* tags deploy to the prod store;
nothing else deploys."""

import os
import re
import unittest

REPO = os.path.dirname(os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__)))))
TAG = "$CI_COMMIT_TAG =~ /^sync-store-v\\d+\\.\\d+\\.\\d+$/"


def jobs(ci):
    """Top-level keys of a GitLab CI file, each with the text of its block."""
    parts = re.split(r"(?m)^([.\w-]+):\n", ci)
    return dict(zip(parts[1::2], parts[2::2]))


def conditions(block):
    """The `if:` of each rule in a job's own `rules:`."""
    return re.findall(r"(?m)^    - if: (.+)$", block)


class SyncStoreCiTest(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        with open(os.path.join(REPO, ".gitlab-ci.yml")) as f:
            cls.jobs = jobs(f.read())

    def test_branches_deploy_when_protected(self):
        rules = conditions(self.jobs[".sync-store-branches"])
        self.assertEqual(len(rules), 2, rules)
        for rule in rules:
            self.assertTrue(rule.startswith(
                '$CI_COMMIT_BRANCH && $CI_COMMIT_REF_PROTECTED == "true" && '), rule)
        self.assertIn('$CI_PIPELINE_SOURCE == "push"', rules[0])
        self.assertIn("$CI_PIPELINE_SOURCE =~ /^(web|api)$/", rules[1])
        # A push deploys only when the store changed.
        self.assertIn("      changes: [server/sync-store/**/*]\n", self.jobs[".sync-store-branches"])

    def test_the_dev_jobs_share_the_rules(self):
        for job in ("sync-store-dev", "sync-store-e2e"):
            self.assertIn("  rules: !reference [.sync-store-branches, rules]\n", self.jobs[job], job)
        lambda_block = self.jobs["sync-store-lambda"]
        self.assertIn("    - !reference [.sync-store-branches, rules]\n", lambda_block)
        self.assertEqual(conditions(lambda_block), [TAG])

    def test_prod_deploys_from_protected_branches_after_the_dev_test_and_from_tags(self):
        block = self.jobs["sync-store-prod"]
        self.assertIn("    - !reference [.sync-store-branches, rules]\n", block)
        self.assertEqual(conditions(block), [TAG])
        self.assertIn("    - sync-store-lambda\n", block)
        # Optional: a tag pipeline has no dev deploy; a branch's waits for the dev test to pass.
        self.assertIn("    - { job: sync-store-e2e, optional: true }\n", block)

    def test_deploys_run_on_the_protected_runner(self):
        self.assertIn("  tags: [lb-linux-protected]", self.jobs[".aws"])
        for job, env in (("sync-store-dev", "dev"), ("sync-store-prod", "prod")):
            block = self.jobs[job]
            self.assertRegex(block, r"(?m)^  extends: \.aws\b", job)
            self.assertIn(f"    - server/sync-store/scripts/deploy.sh {env}\n", block, job)


if __name__ == "__main__":
    unittest.main()
