# This Source Code Form is subject to the terms of the Mozilla Public
# License, v. 2.0. If a copy of the MPL was not distributed with this
# file, You can obtain one at https://mozilla.org/MPL/2.0/.
"""Tests for release-bot.sh: tag, where a push to main tags a release only when VERSIONS' pins change
and the tag names every pin; and bump, whose branch and commit name every pin."""

import os
import shutil
import subprocess
import tempfile
import unittest

SCRIPTS = os.path.dirname(os.path.abspath(__file__))
REPO = os.path.dirname(os.path.dirname(SCRIPTS))


def git(cwd, *args):
    return subprocess.run(["git", *args], cwd=cwd, check=True, capture_output=True,
                          text=True).stdout.strip()


PINS = ("CHROMIUM_VERSION=1.2.3.4\nUNGOOGLED_TAG=1.2.3.4-1\nUNGOOGLED_MACOS_TAG=1.2.3.4-1.1\n"
        "UNGOOGLED_LINUX_TAG=1.2.3.4-1\n")


class TagTest(unittest.TestCase):
    """A repository with release-bot.sh and lib.sh where they live, and a local `origin`."""

    def setUp(self):
        self.tmp = tempfile.mkdtemp(prefix="lb-release-bot-")
        self.addCleanup(shutil.rmtree, self.tmp)
        self.repo = os.path.join(self.tmp, "repo")
        for rel in ("desktop/scripts/release-bot.sh", "chromium/scripts/lib.sh"):
            os.makedirs(os.path.dirname(os.path.join(self.repo, rel)), exist_ok=True)
            shutil.copy2(os.path.join(REPO, rel), os.path.join(self.repo, rel))
        git(self.tmp, "init", "-q", "--bare", "origin.git")
        git(self.repo, "init", "-q")
        git(self.repo, "config", "user.name", "t")
        git(self.repo, "config", "user.email", "t@example.invalid")
        git(self.repo, "remote", "add", "origin", os.path.join(self.tmp, "origin.git"))

    def commit(self, files, remove=()):
        for rel in remove:
            git(self.repo, "rm", "-q", rel)
        for rel, text in files.items():
            path = os.path.join(self.repo, rel)
            os.makedirs(os.path.dirname(path), exist_ok=True)
            with open(path, "w") as f:
                f.write(text)
            git(self.repo, "add", rel)
        git(self.repo, "add", "-A")
        git(self.repo, "commit", "-q", "-m", "c")
        git(self.repo, "push", "-q", "origin", "HEAD:refs/heads/main")
        return git(self.repo, "rev-parse", "HEAD")

    def tag(self, before):
        env = dict(os.environ, LB_DRY_RUN="1", CI_SERVER_HOST="host.invalid",
                   CI_PROJECT_PATH="lb/lb", CI_DEFAULT_BRANCH="main", CI_COMMIT_BEFORE_SHA=before)
        return subprocess.run(["bash", "desktop/scripts/release-bot.sh", "tag"], cwd=self.repo,
                              env=env, capture_output=True, text=True)

    def test_moving_versions_and_rewording_it_tags_nothing(self):
        before = self.commit({"desktop/VERSIONS": "# old\n" + PINS})
        self.commit({"chromium/VERSIONS": "# new header\n# more\n" + PINS},
                    remove=["desktop/VERSIONS"])
        result = self.tag(before)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn("no release", result.stdout)
        self.assertNotIn("refs/tags", result.stdout)

    def test_a_changed_pin_tags(self):
        before = self.commit({"chromium/VERSIONS": PINS})
        self.commit({"chromium/VERSIONS": PINS.replace("MACOS_TAG=1.2.3.4-1.1", "MACOS_TAG=1.2.3.4-1.2")})
        result = self.tag(before)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn("dry run: git push <remote> refs/tags/v1.2.3.4-1", result.stdout)

    def test_a_pin_of_a_platform_with_no_releases_tags_nothing(self):
        # Linux's builds aren't released: its tag catching up rebuilds no macOS release.
        before = self.commit({"chromium/VERSIONS": PINS})
        self.commit({"chromium/VERSIONS": PINS.replace("LINUX_TAG=1.2.3.4-1", "LINUX_TAG=1.2.3.4-1.1")})
        result = self.tag(before)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn("no release", result.stdout)
        self.assertNotIn("refs/tags", result.stdout)

    def test_the_first_versions_file_tags(self):
        before = self.commit({"README": "x\n"})
        self.commit({"chromium/VERSIONS": PINS})
        result = self.tag(before)
        self.assertIn("refs/tags/v1.2.3.4-1", result.stdout, result.stderr)

    def test_an_unknown_previous_commit_fails(self):
        self.commit({"chromium/VERSIONS": PINS})
        result = self.tag("0123456789abcdef0123456789abcdef01234567")
        self.assertNotEqual(result.returncode, 0)
        self.assertNotIn("refs/tags", result.stdout)

    def test_the_tag_names_every_pin(self):
        before = self.commit({"README": "x\n"})
        self.commit({"chromium/VERSIONS": PINS})
        result = self.tag(before)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(git(self.repo, "tag", "-l", "--format=%(contents:subject)", "v1.2.3.4-1"),
                         "Little Browser v1.2.3.4-1 (ungoogled-chromium 1.2.3.4-1; "
                         "macOS 1.2.3.4-1.1, Linux 1.2.3.4-1)")


class BumpTest(TagTest):
    """release-bot.sh bump, with upstream.sh reading stand-in tag lists (LB_UPSTREAM_TAGS)."""

    def setUp(self):
        super().setUp()
        shutil.copy2(os.path.join(REPO, "desktop/scripts/upstream.sh"),
                     os.path.join(self.repo, "desktop/scripts/upstream.sh"))
        self.tags = os.path.join(self.tmp, "tags")
        os.makedirs(self.tags)

    def upstream(self, ug, mac, linux):
        for name, tags in (("ungoogled-chromium", ug), ("ungoogled-chromium-macos", mac),
                           ("ungoogled-chromium-portablelinux", linux)):
            with open(os.path.join(self.tags, name), "w") as f:
                f.write("".join(t + "\n" for t in tags))

    def bump(self):
        env = dict(os.environ, LB_DRY_RUN="1", CI_SERVER_HOST="host.invalid", CI_PROJECT_PATH="lb/lb",
                   CI_DEFAULT_BRANCH="main", LB_UPSTREAM_TAGS=self.tags, GIT_TERMINAL_PROMPT="0")
        env.pop("LB_VERSIONS", None)
        return subprocess.run(["bash", "desktop/scripts/release-bot.sh", "bump"], cwd=self.repo,
                              env=env, capture_output=True, text=True)

    def test_a_release_opens_a_branch_named_by_every_pin(self):
        self.commit({"chromium/VERSIONS": PINS})
        self.upstream(["1.2.3.4-1", "1.2.3.5-1"], ["1.2.3.4-1.1", "1.2.3.5-1.1"], ["1.2.3.4-1", "1.2.3.5-1"])
        result = self.bump()
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn("dry run: git push <remote> HEAD:refs/heads/bump/1.2.3.5-1-macos-1.2.3.5-1.1-linux-1.2.3.5-1",
                      result.stdout)
        self.assertEqual(git(self.repo, "log", "-1", "--format=%s"),
                         "desktop: Chromium 1.2.3.5 (ungoogled-chromium 1.2.3.5-1; macOS 1.2.3.5-1.1, "
                         "Linux 1.2.3.5-1)")
        self.assertIn("UNGOOGLED_LINUX_TAG=1.2.3.5-1\n", git(self.repo, "show", "HEAD:chromium/VERSIONS") + "\n")

    def test_a_platform_behind_is_named_in_the_commit(self):
        # macOS hasn't tagged 1.2.3.5 yet: the bump goes ahead on its older tag, and the commit
        # says its patches that no longer apply need carrying.
        self.commit({"chromium/VERSIONS": PINS})
        self.upstream(["1.2.3.4-1", "1.2.3.5-1"], ["1.2.3.4-1.1"], ["1.2.3.4-1", "1.2.3.5-1"])
        result = self.bump()
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn("HEAD:refs/heads/bump/1.2.3.5-1-macos-1.2.3.4-1.1-linux-1.2.3.5-1", result.stdout)
        body = git(self.repo, "log", "-1", "--format=%b")
        self.assertIn("Not tagged by its platform's repo yet: macOS.", body)
        self.assertIn("desktop/carried/<platform>", body)
        self.assertNotIn("Linux.", body)

    def test_every_platform_caught_up_names_none(self):
        self.commit({"chromium/VERSIONS": PINS})
        self.upstream(["1.2.3.4-1", "1.2.3.5-1"], ["1.2.3.5-1.1"], ["1.2.3.5-1"])
        self.bump()
        self.assertNotIn("Not tagged", git(self.repo, "log", "-1", "--format=%b"))

    def test_the_carried_patches_of_a_platform_that_caught_up_go_in_the_bump(self):
        self.commit({"chromium/VERSIONS": PINS.replace("MACOS_TAG=1.2.3.4-1.1", "MACOS_TAG=1.2.3.3-1.1"),
                     "desktop/carried/mac/patches/series": "a.patch\n",
                     "desktop/carried/linux/patches/series": "b.patch\n"})
        # macOS tags 1.2.3.4; Linux is still behind on a newer release.
        self.upstream(["1.2.3.4-1", "1.2.3.5-1"], ["1.2.3.3-1.1", "1.2.3.4-1.1", "1.2.3.5-1.1"],
                      ["1.2.3.4-1"])
        result = self.bump()
        self.assertEqual(result.returncode, 0, result.stderr)
        files = git(self.repo, "show", "--name-status", "--format=", "HEAD").splitlines()
        self.assertIn("D\tdesktop/carried/mac/patches/series", files)
        self.assertNotIn("D\tdesktop/carried/linux/patches/series", files)
        self.assertEqual(git(self.repo, "status", "--porcelain"), "")

    def test_a_bump_without_carried_patches_commits_only_versions(self):
        self.commit({"chromium/VERSIONS": PINS})
        self.upstream(["1.2.3.4-1", "1.2.3.5-1"], ["1.2.3.5-1.1"], ["1.2.3.5-1"])
        result = self.bump()
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(git(self.repo, "show", "--name-only", "--format=", "HEAD"), "chromium/VERSIONS")

    def test_nothing_new_pushes_nothing(self):
        self.commit({"chromium/VERSIONS": PINS})
        self.upstream(["1.2.3.4-1"], ["1.2.3.4-1.1"], ["1.2.3.4-1"])
        result = self.bump()
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertNotIn("dry run", result.stdout)


if __name__ == "__main__":
    unittest.main()
