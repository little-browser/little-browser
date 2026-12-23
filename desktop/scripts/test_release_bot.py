# This Source Code Form is subject to the terms of the Mozilla Public
# License, v. 2.0. If a copy of the MPL was not distributed with this
# file, You can obtain one at https://mozilla.org/MPL/2.0/.
"""Tests for release-bot.sh: tag, where a push to main tags a release only when VERSIONS' pins change
and the tag names every pin; and bump, whose branch and commit name every pin and which refreshes our
patches' line numbers for the new Chromium."""

import hashlib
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


# Two desktop platform entries as load_platform reads them: each repo and its pin, the rest filled.
PLATFORM_ENTRIES = {
    f"desktop/platforms/{platform}.sh":
        f'PLATFORM_REPO="{repo}"\nPLATFORM_TAG="${pin}"\n'
        f'PLATFORM_REPO_URL="https://github.com/ungoogled-software/{repo}"\n'
        + 'for v in "${LB_PLATFORM_VARS[@]}"; do [ -n "${!v:-}" ] || printf -v "$v" x; done\n'
        + 'for f in "${LB_PLATFORM_HOOKS[@]}"; do eval "$f() { :; }"; done\n'
    for platform, repo, pin in (("mac", "ug-mac", "UNGOOGLED_MACOS_TAG"),
                                ("linux", "ug-linux", "UNGOOGLED_LINUX_TAG"))}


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
        self.remote_is("origin.git")

    def remote_is(self, name):
        """The repository in the temporary folder that stands in for the bot's remote."""
        git(self.repo, "config", "--replace-all", f"url.{os.path.join(self.tmp, name)}.insteadOf",
            "https://lb-bot:dry-run@host.invalid/lb/lb.git")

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
        # No bot token, even where the job running the tests has one: the remote is then the
        # dry-run URL that remote_is points at origin.
        env = dict(os.environ, LB_DRY_RUN="1", CI_SERVER_HOST="host.invalid", LB_BOT_TOKEN="",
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

    def tag_with_remote_tags(self, *tags):
        """tag(), with origin holding <tags>."""
        before = self.commit({"chromium/VERSIONS": PINS})
        self.commit({"chromium/VERSIONS": PINS.replace("MACOS_TAG=1.2.3.4-1.1", "MACOS_TAG=1.2.3.4-1.2")})
        for t in tags:
            git(self.repo, "tag", t)
            git(self.repo, "push", "-q", "origin", f"refs/tags/{t}")
        return self.tag(before)

    def test_the_next_free_revision(self):
        result = self.tag_with_remote_tags("v1.2.3.4-1", "v1.2.3.4-9", "v1.2.3.5-10")
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn("dry run: git push <remote> refs/tags/v1.2.3.4-10", result.stdout)

    def test_a_tag_left_by_a_failed_push_is_made_again(self):
        # A dry run leaves its tag in the checkout, as a push that fails does. The job's next run in
        # that checkout, here for a newer commit, tags the same revision.
        first = self.tag_with_remote_tags("v1.2.3.4-1")
        self.assertEqual(first.returncode, 0, first.stderr)
        before = git(self.repo, "rev-parse", "HEAD")
        head = self.commit({"chromium/VERSIONS": PINS.replace("MACOS_TAG=1.2.3.4-1.1", "MACOS_TAG=1.2.3.4-1.3")})
        result = self.tag(before)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn("dry run: git push <remote> refs/tags/v1.2.3.4-2", result.stdout)
        self.assertEqual(git(self.repo, "rev-parse", "v1.2.3.4-2^{commit}"), head)

    def test_a_remote_whose_tags_cant_be_listed_tags_nothing(self):
        # Not revision 1, as if the version had no release yet.
        before = self.commit({"chromium/VERSIONS": PINS})
        self.commit({"chromium/VERSIONS": PINS.replace("MACOS_TAG=1.2.3.4-1.1", "MACOS_TAG=1.2.3.4-1.2")})
        git(self.repo, "config", "--remove-section", f"url.{os.path.join(self.tmp, 'origin.git')}")
        self.remote_is("missing.git")
        result = self.tag(before)
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("can't list the release tags", result.stderr)
        self.assertNotIn("dry run", result.stdout)
        self.assertEqual(git(self.repo, "tag", "-l"), "")

    def test_no_revision_past_10(self):
        # Android's version code has one digit for the revision (android/scripts/version_code.py).
        result = self.tag_with_remote_tags("v1.2.3.4-1", "v1.2.3.4-10")
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("1.2.3.4 has no free revision left after -10", result.stderr)
        self.assertNotIn("refs/tags", result.stdout)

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
        # GitHub is a local folder, with no repositories unless a test makes them, and curl copies
        # from another.
        self.github = os.path.join(self.tmp, "github")
        self.downloads = os.path.join(self.tmp, "downloads")
        os.makedirs(self.downloads)
        self.bin = os.path.join(self.tmp, "bin")
        os.makedirs(self.bin)
        curl = os.path.join(self.bin, "curl")
        with open(curl, "w") as f:   # curl -fsSL -o <file> <url>
            f.write(f'#!/bin/sh\ncp "{self.downloads}/$(basename "$4")" "$3"\n')
        os.chmod(curl, 0o755)

    def upstream(self, ug, mac, linux):
        for name, tags in (("ungoogled-chromium", ug), ("ungoogled-chromium-macos", mac),
                           ("ungoogled-chromium-portablelinux", linux)):
            with open(os.path.join(self.tags, name), "w") as f:
                f.write("".join(t + "\n" for t in tags))

    def bump(self):
        env = dict(os.environ, LB_DRY_RUN="1", CI_SERVER_HOST="host.invalid", CI_PROJECT_PATH="lb/lb",
                   CI_DEFAULT_BRANCH="main", LB_UPSTREAM_TAGS=self.tags, GIT_TERMINAL_PROMPT="0",
                   LB_BOT_TOKEN="", PATH=self.bin + os.pathsep + os.environ["PATH"],
                   GIT_CONFIG_COUNT="1", GIT_CONFIG_VALUE_0="https://github.com/",
                   GIT_CONFIG_KEY_0=f"url.file://{self.github}/.insteadOf")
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
        # Every platform repo caught up: the title is the Chromium version alone, and the body
        # names every pin.
        self.assertEqual(git(self.repo, "log", "-1", "--format=%s"), "desktop: Chromium 1.2.3.5")
        self.assertIn("merge_request.title=Chromium 1.2.3.5 ", result.stdout)
        body = git(self.repo, "log", "-1", "--format=%b")
        self.assertIn("Chromium 1.2.3.5, built on every platform with ungoogled-chromium 1.2.3.5-1.", body)
        self.assertIn("macOS 1.2.3.5-1.1, Linux 1.2.3.5-1.", body)
        self.assertIn("UNGOOGLED_LINUX_TAG=1.2.3.5-1\n", git(self.repo, "show", "HEAD:chromium/VERSIONS") + "\n")

    def test_a_platform_behind_is_named_in_the_commit(self):
        # macOS hasn't tagged 1.2.3.5 yet: the bump goes ahead on its older tag, and the commit
        # says its patches that no longer apply need carrying.
        self.commit({"chromium/VERSIONS": PINS})
        self.upstream(["1.2.3.4-1", "1.2.3.5-1"], ["1.2.3.4-1.1"], ["1.2.3.4-1", "1.2.3.5-1"])
        result = self.bump()
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn("HEAD:refs/heads/bump/1.2.3.5-1-macos-1.2.3.4-1.1-linux-1.2.3.5-1", result.stdout)
        # The title says macOS builds Chromium 1.2.3.5 too, on its repo's older tag.
        title = "Chromium 1.2.3.5 (macOS repo still at 1.2.3.4-1.1)"
        self.assertEqual(git(self.repo, "log", "-1", "--format=%s"), "desktop: " + title)
        self.assertIn(f"merge_request.title={title} ", result.stdout)
        body = git(self.repo, "log", "-1", "--format=%b")
        self.assertIn("Not tagged by its platform's repo yet: macOS.", body)
        self.assertIn("desktop/carried/<platform>", body)
        self.assertNotIn("Linux.", body)

    def test_every_platform_behind_is_named_in_the_title(self):
        self.commit({"chromium/VERSIONS": PINS})
        self.upstream(["1.2.3.4-1", "1.2.3.5-1"], ["1.2.3.4-1.1"], ["1.2.3.4-1"])
        result = self.bump()
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(git(self.repo, "log", "-1", "--format=%s"),
                         "desktop: Chromium 1.2.3.5 (macOS repo still at 1.2.3.4-1.1, "
                         "Linux repo still at 1.2.3.4-1)")

    def test_a_platform_repo_moving_on_the_same_chromium_names_its_tags(self):
        # Chromium 1.2.3.5 is pinned with macOS still on 1.2.3.3; macOS then tags 1.2.3.4, not yet
        # 1.2.3.5. The title is about the macOS repo's tags, not a Chromium version already built.
        self.commit({"chromium/VERSIONS": PINS.replace("1.2.3.4", "1.2.3.5").replace(
            "MACOS_TAG=1.2.3.5-1.1", "MACOS_TAG=1.2.3.3-1.1")})
        self.upstream(["1.2.3.5-1"], ["1.2.3.3-1.1", "1.2.3.4-1.1"], ["1.2.3.5-1"])
        result = self.bump()
        self.assertEqual(result.returncode, 0, result.stderr)
        title = "macOS repo 1.2.3.3-1.1 to 1.2.3.4-1.1, on Chromium 1.2.3.5 (macOS repo still behind)"
        self.assertEqual(git(self.repo, "log", "-1", "--format=%s"), "desktop: " + title)
        self.assertIn(f"merge_request.title={title} ", result.stdout)
        body = git(self.repo, "log", "-1", "--format=%b")
        self.assertIn("Merging it tags the next release of Chromium 1.2.3.5.", body)
        self.assertIn("Not tagged by its platform's repo yet: macOS.", body)

    def carried_bump(self, pins, carried, mac, linux):
        """A bump from <pins>, with carried folders {platform: TAG text, or None for none}."""
        files = {"chromium/VERSIONS": pins, **PLATFORM_ENTRIES}
        for platform, tag in carried.items():
            files[f"desktop/carried/{platform}/patches/series"] = "a.patch\n"
            if tag is not None:
                files[f"desktop/carried/{platform}/TAG"] = tag
        self.commit(files)
        self.upstream(["1.2.3.4-1"], mac, linux)
        result = self.bump()
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn("dry run: git push", result.stdout)
        self.assertNotIn("No such file", result.stderr)
        return git(self.repo, "log", "-1", "--format=%b")

    def test_carried_copies_for_the_old_tag_are_named_for_checking(self):
        # macOS moves to a newer tag, still behind: our copies were made for its old one.
        body = self.carried_bump(PINS.replace("MACOS_TAG=1.2.3.4-1.1", "MACOS_TAG=1.2.3.2-1.1"),
                                 {"mac": " 1.2.3.2-1.1\r\n"}, ["1.2.3.2-1.1", "1.2.3.3-1.1"],
                                 ["1.2.3.4-1"])
        self.assertIn("desktop/carried/mac was made for its repo's tag 1.2.3.2-1.1, not 1.2.3.3-1.1:\n"
                      "check its copies and series against 1.2.3.3-1.1, rebase what changed, then write "
                      "1.2.3.3-1.1 to\ndesktop/carried/mac/TAG.", body)

    def test_carried_copies_without_a_tag_are_named_for_checking(self):
        body = self.carried_bump(PINS.replace("LINUX_TAG=1.2.3.4-1", "LINUX_TAG=1.2.3.2-1"),
                                 {"linux": None}, ["1.2.3.4-1.1"], ["1.2.3.2-1", "1.2.3.3-1"])
        self.assertIn("desktop/carried/linux was made for its repo's tag (none: no TAG file), not "
                      "1.2.3.3-1:", body)
        self.assertNotIn("desktop/carried/mac", body)

    def test_carried_copies_for_the_pinned_tag_need_no_checking(self):
        # Only Linux moves: the macOS copies are still for macOS's pinned tag.
        body = self.carried_bump(PINS.replace("MACOS_TAG=1.2.3.4-1.1", "MACOS_TAG=1.2.3.2-1.1")
                                 .replace("LINUX_TAG=1.2.3.4-1", "LINUX_TAG=1.2.3.3-1"),
                                 {"mac": "1.2.3.2-1.1\n"}, ["1.2.3.2-1.1"], ["1.2.3.3-1", "1.2.3.4-1"])
        self.assertNotIn("was made for its repo's tag", body)

    def test_no_carried_copies_name_none(self):
        body = self.carried_bump(PINS.replace("LINUX_TAG=1.2.3.4-1", "LINUX_TAG=1.2.3.3-1"), {},
                                 ["1.2.3.4-1.1"], ["1.2.3.3-1", "1.2.3.4-1"])
        self.assertNotIn("was made for its repo's tag", body)

    def test_a_new_chromium_tags_its_release(self):
        self.commit({"chromium/VERSIONS": PINS})
        self.upstream(["1.2.3.4-1", "1.2.3.5-1"], ["1.2.3.4-1.1", "1.2.3.5-1.1"], ["1.2.3.4-1", "1.2.3.5-1"])
        self.assertEqual(self.bump().returncode, 0)
        self.assertTrue(git(self.repo, "log", "-1", "--format=%b").startswith(
            "Opened by the upstream-watch job. Merging it tags the release.\n"))

    def test_only_an_unreleased_platform_moving_tags_no_release(self):
        # Linux catches up on the same Chromium: its pin makes no release (RELEASED_PINS), and
        # merging the bump tags none.
        self.commit({"chromium/VERSIONS": PINS.replace("LINUX_TAG=1.2.3.4-1", "LINUX_TAG=1.2.3.3-1")})
        self.upstream(["1.2.3.4-1"], ["1.2.3.4-1.1"], ["1.2.3.3-1", "1.2.3.4-1"])
        result = self.bump()
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(git(self.repo, "log", "-1", "--format=%s"),
                         "desktop: Linux repo 1.2.3.3-1 to 1.2.3.4-1, on Chromium 1.2.3.4")
        body = git(self.repo, "log", "-1", "--format=%b")
        self.assertIn("Merging it tags no release: only pins of platforms with no releases yet move.",
                      body)
        merged = git(self.repo, "rev-parse", "HEAD")
        git(self.repo, "push", "-q", "origin", "HEAD:refs/heads/main")
        tagged = self.tag(git(self.repo, "rev-parse", merged + "~1"))
        self.assertIn("no release", tagged.stdout)

    def test_old_pins_are_read_as_the_build_reads_them(self):
        # Quotes and a comment on the old pins, as sourcing VERSIONS allows: the Chromium version
        # still reads as unchanged, and only the pin that moved is named.
        self.commit({"chromium/VERSIONS": 'CHROMIUM_VERSION="1.2.3.4"  # pinned\n'
                     'UNGOOGLED_TAG="1.2.3.4-1"\nUNGOOGLED_MACOS_TAG=1.2.3.3-1.1 # behind\n'
                     "UNGOOGLED_LINUX_TAG=1.2.3.4-1\n"})
        self.upstream(["1.2.3.4-1"], ["1.2.3.3-1.1", "1.2.3.4-1.1"], ["1.2.3.4-1"])
        result = self.bump()
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(git(self.repo, "log", "-1", "--format=%s"),
                         "desktop: macOS repo 1.2.3.3-1.1 to 1.2.3.4-1.1, on Chromium 1.2.3.4")

    def test_a_platform_joining_on_the_same_chromium_is_named_at_its_tag(self):
        self.commit({"chromium/VERSIONS": PINS.replace("UNGOOGLED_LINUX_TAG=1.2.3.4-1\n", "")})
        self.upstream(["1.2.3.4-1"], ["1.2.3.4-1.1"], ["1.2.3.4-1"])
        result = self.bump()
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(git(self.repo, "log", "-1", "--format=%s"),
                         "desktop: Linux repo at 1.2.3.4-1, on Chromium 1.2.3.4")

    def test_a_new_ungoogled_revision_names_every_tag_that_moved(self):
        self.commit({"chromium/VERSIONS": PINS})
        self.upstream(["1.2.3.4-1", "1.2.3.4-2"], ["1.2.3.4-1.1", "1.2.3.4-2.1"], ["1.2.3.4-1", "1.2.3.4-2"])
        result = self.bump()
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(git(self.repo, "log", "-1", "--format=%s"),
                         "desktop: ungoogled-chromium 1.2.3.4-1 to 1.2.3.4-2, macOS repo 1.2.3.4-1.1 "
                         "to 1.2.3.4-2.1, Linux repo 1.2.3.4-1 to 1.2.3.4-2, on Chromium 1.2.3.4")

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

    def refreshing(self, checks='"$2" = mac', tarball=b"tarball", digest=None, tag="1.2.3.5-1"):
        """A new release that can be fetched, two platforms, and a check_patches.py that refreshes a
        patch, then passes for the platforms <checks> says."""
        github = os.path.join(self.github, "ungoogled-software")
        for name in ("ungoogled-chromium", "ug-mac", "ug-linux"):
            repo = os.path.join(github, name)
            os.makedirs(repo)
            git(repo, "init", "-q")
            git(repo, "-c", "user.name=t", "-c", "user.email=t@example.invalid", "commit", "-q",
                "--allow-empty", "-m", "c")
            git(repo, "tag", "1.2.3.5-1.1" if name == "ug-mac" else tag)
        name = "chromium-1.2.3.5-lite.tar.xz"
        with open(os.path.join(self.downloads, name), "wb") as f:
            f.write(tarball)
        digest = digest or hashlib.sha256(tarball).hexdigest()
        with open(os.path.join(self.downloads, name + ".hashes"), "w") as f:
            f.write(f"md5  0  {name}\nsha256  {digest}  {name}\n")
        files = {"chromium/VERSIONS": PINS,
                 ".gitignore": "desktop/build/\ndesktop/third_party/\n",
                 "chromium/patches/a.patch": "old\n", "desktop/patches/series": "\n",
                 # Stands in for check_patches.py: run with `python3 -I`, so it is Python.
                 "chromium/scripts/check_patches.py":
                     "import os, subprocess, sys\n"
                     "args = sys.argv[1:]\n"
                     "root = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))\n"
                     "assert os.path.exists(root + '/desktop/build/download_cache/" + name + "')\n"
                     "open(root + '/chromium/patches/a.patch', 'a').write(' '.join(args) + '\\n')\n"
                     f"sys.exit(subprocess.call(['sh', '-c', '[ {checks} ]', 'sh', *args]))\n"}
        files.update(PLATFORM_ENTRIES)
        self.commit(files)
        self.upstream(["1.2.3.4-1", "1.2.3.5-1"], ["1.2.3.5-1.1"], ["1.2.3.5-1"])
        return self.bump()

    def committed(self):
        return git(self.repo, "show", "--name-only", "--format=", "HEAD").splitlines()

    def test_a_bump_refreshes_our_patches_for_every_platform(self):
        result = self.refreshing(checks="1 = 1")
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(git(self.repo, "show", "HEAD:chromium/patches/a.patch"),
                         "old\n--platform linux --refresh\n--platform mac --refresh")
        self.assertEqual(self.committed(), ["chromium/VERSIONS", "chromium/patches/a.patch"])
        self.assertIn("line numbers refreshed", git(self.repo, "log", "-1", "--format=%b"))
        self.assertIn("dry run: git push", result.stdout)
        self.assertEqual(git(self.repo, "status", "--porcelain"), "")

    def test_a_platform_whose_patches_need_a_person_doesnt_stop_the_bump(self):
        result = self.refreshing(checks='"$2" = mac')
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn("linux's patches need a person", result.stderr)
        self.assertNotIn("mac's patches need a person", result.stderr)
        self.assertIn("--platform mac", git(self.repo, "show", "HEAD:chromium/patches/a.patch"))
        self.assertIn("dry run: git push", result.stdout)

    def test_a_tarball_that_doesnt_match_its_checksum_refreshes_nothing(self):
        result = self.refreshing(digest="0" * 64)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn("doesn't match its published checksum", result.stderr)
        self.assertEqual(self.committed(), ["chromium/VERSIONS"])
        self.assertNotIn("refreshed", git(self.repo, "log", "-1", "--format=%b"))
        self.assertIn("dry run: git push", result.stdout)

    def test_a_release_that_cant_be_cloned_still_bumps(self):
        result = self.refreshing(tag="another-tag")
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn("patches not refreshed", result.stderr)
        self.assertEqual(self.committed(), ["chromium/VERSIONS"])
        self.assertIn("dry run: git push", result.stdout)


if __name__ == "__main__":
    unittest.main()
