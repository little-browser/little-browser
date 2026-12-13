# This Source Code Form is subject to the terms of the Mozilla Public
# License, v. 2.0. If a copy of the MPL was not distributed with this
# file, You can obtain one at https://mozilla.org/MPL/2.0/.
"""The iOS CI jobs in .gitlab-ci.yml: lb-core-ffi checked on every push, and the Mac job leaving
the release jobs' tree on the shared runner alone."""

import os
import re
import unittest

IOS = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
REPO = os.path.dirname(IOS)


def jobs(ci):
    """Top-level keys of a GitLab CI file, each with the text of its block."""
    parts = re.split(r"(?m)^([.\w-]+):\n", ci)
    return dict(zip(parts[1::2], parts[2::2]))


class IosCiTest(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        with open(os.path.join(REPO, ".gitlab-ci.yml")) as f:
            cls.jobs = jobs(f.read())

    def test_the_bindings_are_checked_on_every_push(self):
        block = self.jobs["ios-ffi"]
        self.assertRegex(block, r"(?m)^  extends: \.check$")
        self.assertRegex(block, r"(?m)^  tags: \[lb-linux\]$")
        self.assertIn("cd ios/lb-core-ffi", block)
        for check in ["cargo fmt --check", "cargo clippy --locked --all-targets -- -D warnings",
                      "cargo test --locked"]:
            self.assertIn(check, block)

    def test_the_mac_job_keeps_the_release_trees(self):
        block = self.jobs["ios-arm64"]
        flags = re.search(r"(?m)^    GIT_CLEAN_FLAGS: (.+)$", block)
        self.assertIsNotNone(flags, "the default clean deletes desktop/build/")
        for kept in ["desktop/build/", "desktop/third_party/"]:
            self.assertIn(f"-e {kept}", flags.group(1))
        # The same as the other job on that runner that checks out after a release build.
        package = re.search(r"(?m)^    GIT_CLEAN_FLAGS: (.+)$", self.jobs["macos-x64-package"])
        self.assertEqual(flags.group(1), package.group(1))

    def test_the_mac_job_has_the_tools_test_sh_runs(self):
        block = self.jobs["ios-arm64"]
        self.assertIn("rustup component add clippy rustfmt", block)
        self.assertIn("rustup target add aarch64-apple-ios aarch64-apple-ios-sim", block)
        self.assertIn("ios/scripts/test.sh", block)

    def test_the_mac_job_is_offered_only_where_its_runner_can_take_it(self):
        # The lb-macos-arm64 runner is protected: on an unprotected branch or a merge request the
        # job would wait for a runner forever, so it isn't offered there.
        rules = self.jobs["ios-arm64"].split("  rules:\n", 1)[1].split("\n  timeout:", 1)[0]
        entries = re.split(r"(?m)^    - ", rules)[1:]
        manual = [entry for entry in entries if "when: manual" in entry]
        self.assertEqual(len(manual), 1, rules)
        self.assertIn('if: $CI_COMMIT_REF_PROTECTED == "true"', manual[0])
        for entry in entries:
            self.assertRegex(entry, r"^if: ", f"a rule with no condition: {entry!r}")

    def test_the_mac_job_runs_when_lb_core_or_its_workspace_changes(self):
        changes = re.search(r"(?m)^      changes: \[(.+)\]$", self.jobs["ios-arm64"]).group(1)
        for path in ["ios/**/*", "core/lb-core/**/*", "core/Cargo.toml", "branding/exports/ios/**/*"]:
            self.assertIn(path, changes.split(", "))


if __name__ == "__main__":
    unittest.main()
