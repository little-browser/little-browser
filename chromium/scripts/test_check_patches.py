# This Source Code Form is subject to the terms of the Mozilla Public
# License, v. 2.0. If a copy of the MPL was not distributed with this
# file, You can obtain one at https://mozilla.org/MPL/2.0/.
"""Tests for check_patches.py on a stand-in checkout: a Chromium tarball of a few files,
ungoogled-chromium's core series, a platform repo's series, our carried copies of its patches
(desktop/carried/<platform>/patches) and our own series. The clones are git repos at their pinned
tags, as fetch.sh leaves them. The platform's whole series is checked, with our carried copies in
place of its own patches; ours apply on top, strictly. Every platform in desktop/platforms/ is
checked unless --platform names one."""

import contextlib
import io
import os
import shutil
import subprocess
import sys
import tarfile
import tempfile
import unittest

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import check_patches  # noqa: E402

VERSION = "1.2.3.4"


def write(path, text):
    os.makedirs(os.path.dirname(path), exist_ok=True)
    with open(path, "w") as f:
        f.write(text)


def read(path):
    with open(path) as f:
        return f.read()


def lines(prefix, count):
    return "".join(f"{prefix}{n}\n" for n in range(1, count + 1))


def patch(path, before, after):
    """A one-hunk unified diff of a three-line file whose middle line changes."""
    return (f"--- a/{path}\n+++ b/{path}\n@@ -1,3 +1,3 @@\n {before[0]}\n-{before[1]}\n+{after}\n"
            f" {before[2]}\n")


class CheckPatchesTest(unittest.TestCase):
    def setUp(self):
        self.root = tempfile.mkdtemp(prefix="lb-check-patches-")
        self.addCleanup(shutil.rmtree, self.root)
        self.chromium = os.path.join(self.root, "chromium")
        self.desktop = os.path.join(self.root, "desktop")
        for name, value in (("CHROMIUM", self.chromium), ("DESKTOP", self.desktop)):
            old = getattr(check_patches, name)
            setattr(check_patches, name, value)
            self.addCleanup(setattr, check_patches, name, old)

        # The platform repo is behind the release (1.0.0.0-2), so its patches may be carried.
        write(os.path.join(self.chromium, "VERSIONS"),
              f"CHROMIUM_VERSION={VERSION}\nUNGOOGLED_TAG=1.0.0.0-2\nUNGOOGLED_TEST_TAG=1.0.0.0-1.1\n")
        write(os.path.join(self.desktop, "platforms", "test.sh"),
              'PLATFORM_REPO="ug-test"\nPLATFORM_TAG="$UNGOOGLED_TEST_TAG"\n'
              'PLATFORM_REPO_URL="https://example.invalid/ug-test"\n')
        write(os.path.join(self.desktop, "patches", "ungoogled-exclude.txt"), "")
        # The tarball: a file only the platform's patches touch, and one ours touch.
        files = {"build/tool.gn": "one\ntwo\nthree\n", "chrome/page.cc": "a\nb\nc\n"}
        self.tarball(files)
        # ungoogled-chromium's core series changes nothing here. Both clones are at their pins.
        self.clone(os.path.join(self.desktop, "third_party", "ungoogled-chromium"), "1.0.0.0-2")
        write(os.path.join(self.desktop, "third_party", "ungoogled-chromium", "patches", "series"), "")
        self.clone(os.path.join(self.desktop, "third_party", "ug-test"), "1.0.0.0-1.1")
        self.platform = os.path.join(self.desktop, "third_party", "ug-test", "patches")
        self.carried = os.path.join(self.desktop, "carried", "test", "patches")
        # Our copies, when a test makes some, are for the pinned platform tag.
        write(os.path.join(self.desktop, "carried", "test", "TAG"), "1.0.0.0-1.1\n")
        # Ours: one patch on chrome/page.cc.
        write(os.path.join(self.chromium, "patches", "series"), "")
        write(os.path.join(self.desktop, "patches", "series"), "lb/page.patch\n")
        write(os.path.join(self.desktop, "patches", "lb", "page.patch"),
              patch("chrome/page.cc", ["a", "b", "c"], "B"))

    def platform_series(self, patches, folder=None):
        folder = folder or self.platform
        write(os.path.join(folder, "series"), "".join(f"{name}\n" for name in patches))
        for name, text in patches.items():
            write(os.path.join(folder, name), text)

    def tarball(self, files):
        src = os.path.join(self.root, "tarball-src", f"chromium-{VERSION}")
        for rel, text in files.items():
            write(os.path.join(src, rel), text)
        path = os.path.join(self.desktop, "build", "download_cache", f"chromium-{VERSION}-lite.tar.xz")
        os.makedirs(os.path.dirname(path), exist_ok=True)
        with tarfile.open(path, "w:xz") as tar:
            tar.add(src, arcname=f"chromium-{VERSION}")

    def our_patch(self):
        return read(os.path.join(self.desktop, "patches", "lb", "page.patch"))

    def clone(self, folder, tag):
        """A git clone of a repo at the commit the tag names, as fetch.sh's clone_at leaves it;
        a clone made earlier gets the tag on its commit."""
        commands = [["tag", tag]]
        if not os.path.isdir(os.path.join(folder, ".git")):
            os.makedirs(folder, exist_ok=True)
            commands = [["init", "-q"],
                        ["-c", "user.name=t", "-c", "user.email=t@example.invalid", "commit", "-q",
                         "--allow-empty", "-m", "c"]] + commands
        for command in commands:
            subprocess.run(["git", "-C", folder, *command], check=True)

    def other_platform(self, patches=None, tag="1.0.0.0-1.1", cloned=True):
        """A second desktop platform, "other", with its repo's series (empty unless given), its
        clone at the pinned tag unless another tag is given, or no clone at all."""
        write(os.path.join(self.desktop, "platforms", "other.sh"),
              'PLATFORM_REPO="ug-other"\nPLATFORM_TAG="$UNGOOGLED_TEST_TAG"\n'
              'PLATFORM_REPO_URL="https://example.invalid/ug-other"\n')
        if cloned:
            self.clone(os.path.join(self.desktop, "third_party", "ug-other"), tag)
        self.platform_series(patches or {},
                             os.path.join(self.desktop, "third_party", "ug-other", "patches"))

    def run_check(self, *args, platform="test"):
        """Runs the checker for the platform (None: every platform): exit code and output."""
        argv, out, err = sys.argv, io.StringIO(), io.StringIO()
        sys.argv = ["check_patches.py", *(["--platform", platform] if platform else []), *args]
        try:
            with contextlib.redirect_stdout(out), contextlib.redirect_stderr(err):
                check_patches.main()
            return 0, out.getvalue() + err.getvalue()
        except SystemExit as e:
            return 1, out.getvalue() + err.getvalue() + str(e.code)
        finally:
            sys.argv = argv

    def test_the_platforms_patches_apply(self):
        self.platform_series({"p/tool.patch": patch("build/tool.gn", ["one", "two", "three"], "TWO")})
        code, out = self.run_check()
        self.assertEqual(code, 0, out)
        self.assertIn("test: OK, 1 patches apply cleanly to 2 files", out)

    def test_a_platform_patch_on_a_file_ours_dont_touch_is_checked_too(self):
        # The platform repo's patch was made for an older release: it no longer applies.
        self.platform_series({"p/tool.patch": patch("build/tool.gn", ["one", "old", "three"], "TWO")})
        code, out = self.run_check()
        self.assertEqual(code, 1)
        self.assertIn("ug-test's patches failed", out)
        self.assertIn("desktop/carried/test/patches", out)
        self.assertIn("p/tool.patch -> build/tool.gn", out)

    def test_our_carried_copy_takes_the_repos_place(self):
        self.platform_series({"p/tool.patch": patch("build/tool.gn", ["one", "old", "three"], "TWO")})
        write(os.path.join(self.carried, "p/tool.patch"),
              patch("build/tool.gn", ["one", "two", "three"], "TWO"))
        code, out = self.run_check()
        self.assertEqual(code, 0, out)

    def test_a_carried_series_drops_a_patch_the_release_has_already(self):
        self.platform_series({"p/tool.patch": patch("build/tool.gn", ["one", "old", "three"], "TWO"),
                              "p/other.patch": patch("chrome/page.cc", ["x", "y", "z"], "Y")})
        write(os.path.join(self.carried, "series"), "p/tool.patch\n")
        write(os.path.join(self.carried, "p/tool.patch"),
              patch("build/tool.gn", ["one", "two", "three"], "TWO"))
        code, out = self.run_check()
        self.assertEqual(code, 0, out)

    def stale_tag(self):
        write(os.path.join(self.desktop, "carried", "test", "TAG"), "0.9.0.0-1.1\n")

    def test_carried_copies_made_for_another_platform_tag_fail_it(self):
        # The pin moved to a newer tag, still behind the release: the copies may miss its changes.
        self.platform_series({"p/tool.patch": patch("build/tool.gn", ["one", "two", "three"], "TWO")})
        write(os.path.join(self.carried, "series"), "p/tool.patch\n")
        self.stale_tag()
        code, out = self.run_check()
        self.assertEqual(code, 1)
        self.assertIn("desktop/carried/test holds copies of test's patches made for its tag "
                      "0.9.0.0-1.1, not 1.0.0.0-1.1 (chromium/VERSIONS)", out)
        self.assertIn("write 1.0.0.0-1.1 to ", out)
        self.assertIn("1 problem(s)", out)

    def test_a_stale_tag_still_names_the_platform_patches_that_fail(self):
        self.platform_series({"p/tool.patch": patch("build/tool.gn", ["one", "old", "three"], "TWO")})
        self.stale_tag()
        code, out = self.run_check()
        self.assertEqual(code, 1)
        self.assertIn("p/tool.patch -> build/tool.gn", out)
        self.assertIn("made for its tag 0.9.0.0-1.1", out)
        self.assertIn("the pinned tag in desktop/carried/test/TAG", out)

    def test_a_stale_tag_still_refreshes_ours(self):
        self.moved()
        self.stale_tag()
        code, out = self.run_check("--refresh")
        self.assertEqual(code, 1)
        self.assertIn("refreshed lb/page.patch -> chrome/page.cc", out)
        self.assertIn("made for its tag 0.9.0.0-1.1", out)

    def test_carried_copies_without_a_tag_fail_it(self):
        self.platform_series({"p/tool.patch": patch("build/tool.gn", ["one", "two", "three"], "TWO")})
        os.remove(os.path.join(self.desktop, "carried", "test", "TAG"))
        code, out = self.run_check()
        self.assertEqual(code, 1)
        self.assertIn("made for its tag (none: no TAG file)", out)

    def test_carried_copies_of_a_repo_that_caught_up_are_to_delete(self):
        # As fetch.sh says: the repo has tagged the release, so the copies go, TAG or not.
        self.platform_series({"p/tool.patch": patch("build/tool.gn", ["one", "two", "three"], "TWO")})
        write(os.path.join(self.chromium, "VERSIONS"),
              f"CHROMIUM_VERSION={VERSION}\nUNGOOGLED_TAG=1.0.0.0-1\nUNGOOGLED_TEST_TAG=1.0.0.0-1.1\n")
        self.clone(os.path.join(self.desktop, "third_party", "ungoogled-chromium"), "1.0.0.0-1")
        code, out = self.run_check()
        self.assertEqual(code, 1)
        self.assertIn("test's repo has tagged ungoogled-chromium 1.0.0.0-1 (1.0.0.0-1.1): delete ", out)

    def test_pins_are_read_as_the_build_reads_them(self):
        # Quotes and a comment, as sourcing VERSIONS allows, and an entry without quotes.
        self.platform_series({"p/tool.patch": patch("build/tool.gn", ["one", "two", "three"], "TWO")})
        write(os.path.join(self.chromium, "VERSIONS"),
              f'CHROMIUM_VERSION={VERSION}\nUNGOOGLED_TAG="1.0.0.0-2"\n'
              'UNGOOGLED_TEST_TAG=1.0.0.0-1.1  # behind\n')
        write(os.path.join(self.desktop, "platforms", "test.sh"),
              'PLATFORM_REPO="ug-test"\nPLATFORM_TAG=$UNGOOGLED_TEST_TAG\n')
        write(os.path.join(self.desktop, "carried", "test", "TAG"), " 1.0.0.0-1.1\r\n")
        code, out = self.run_check()
        self.assertEqual(code, 0, out)

    def test_no_carried_copies_need_no_tag(self):
        self.platform_series({"p/tool.patch": patch("build/tool.gn", ["one", "two", "three"], "TWO")})
        shutil.rmtree(os.path.join(self.desktop, "carried"))
        code, out = self.run_check()
        self.assertEqual(code, 0, out)

    def test_an_excluded_platform_patch_isnt_checked(self):
        self.platform_series({"p/tool.patch": patch("build/tool.gn", ["one", "old", "three"], "TWO")})
        write(os.path.join(self.desktop, "patches", "ungoogled-exclude.txt"), "p/tool.patch\n")
        code, out = self.run_check()
        self.assertEqual(code, 0, out)

    def test_ours_apply_on_top_of_the_carried_copy(self):
        self.platform_series({"p/page.patch": patch("chrome/page.cc", ["a", "old", "c"], "b2")})
        write(os.path.join(self.carried, "p/page.patch"), patch("chrome/page.cc", ["a", "b", "c"], "b2"))
        write(os.path.join(self.desktop, "patches", "lb", "page.patch"),
              patch("chrome/page.cc", ["a", "b2", "c"], "B"))
        code, out = self.run_check()
        self.assertEqual(code, 0, out)

    # Upstream added lines above both of our hunks, a different number above each.
    MOVED = "new1\nnew2\n" + lines("x", 5) + "a\nb\nc\n" + "new3\n" + lines("y", 20) + "d\ne\nf\n"
    OURS = ("# Why: we need it.\n--- a/chrome/page.cc\n+++ b/chrome/page.cc\n"
            "@@ -6,3 +6,4 @@ somewhere\n a\n-b\n+B\n+B2\n c\n"
            "@@ -29,3 +30,3 @@\n d\n-e\n+E\n f\n")

    def moved(self, page=MOVED, ours=OURS):
        self.platform_series({})
        self.tarball({"chrome/page.cc": page})
        write(os.path.join(self.desktop, "patches", "lb", "page.patch"), ours)

    def test_an_offset_fails_and_changes_no_patch(self):
        self.moved()
        code, out = self.run_check()
        self.assertEqual(code, 1)
        self.assertIn("applies only with fuzz or an offset", out)
        self.assertEqual(self.our_patch(), self.OURS)

    def test_refresh_rewrites_the_line_numbers_only(self):
        self.moved()
        code, out = self.run_check("--refresh")
        self.assertEqual(code, 0, out)
        self.assertIn("refreshed lb/page.patch -> chrome/page.cc", out)
        self.assertEqual(self.our_patch(), self.OURS.replace("-6,3 +6,4", "-8,3 +8,4")
                         .replace("-29,3 +30,3", "-32,3 +33,3"))
        code, out = self.run_check()
        self.assertEqual(code, 0, out)

    def test_refresh_moves_hunks_up_too(self):
        self.moved(page="a\nb\nc\n" + lines("y", 20) + "d\ne\nf\n")
        code, out = self.run_check("--refresh")
        self.assertEqual(code, 0, out)
        self.assertIn("@@ -1,3 +1,4 @@ somewhere\n", self.our_patch())
        self.assertIn("@@ -24,3 +25,3 @@\n", self.our_patch())

    def test_refresh_leaves_a_patch_that_fits_alone(self):
        self.moved(page=lines("x", 5) + "a\nb\nc\n" + lines("y", 20) + "d\ne\nf\n")
        code, out = self.run_check("--refresh")
        self.assertEqual(code, 0, out)
        self.assertNotIn("refreshed", out)
        self.assertEqual(self.our_patch(), self.OURS)

    def test_refresh_refreshes_only_the_file_that_moved(self):
        other = "--- a/build/tool.gn\n+++ b/build/tool.gn\n@@ -1,3 +1,3 @@\n one\n-two\n+TWO\n three\n"
        self.moved(ours=self.OURS + other)
        code, out = self.run_check("--refresh")
        self.assertEqual(code, 0, out)
        self.assertTrue(self.our_patch().endswith(other))

    def test_refresh_refreshes_a_later_patch_of_the_same_file(self):
        # The second patch is numbered for the file after the first.
        self.moved()
        write(os.path.join(self.desktop, "patches", "series"), "lb/page.patch\nlb/more.patch\n")
        more = os.path.join(self.desktop, "patches", "lb", "more.patch")
        write(more, "--- a/chrome/page.cc\n+++ b/chrome/page.cc\n@@ -30,3 +30,3 @@\n d\n-E\n+E2\n f\n")
        code, out = self.run_check("--refresh")
        self.assertEqual(code, 0, out)
        with open(more) as f:
            self.assertIn("@@ -33,3 +33,3 @@\n", f.read())

    def test_refresh_leaves_fuzz_to_a_person(self):
        # A context line changed as well as moving.
        ours = self.OURS.replace(" a\n-b", " z\n a\n-b").replace("-6,3 +6,4", "-5,4 +5,5")
        self.moved(ours=ours.replace(" c\n@@", " c\n y1\n y2\n@@").replace("-5,4 +5,5", "-5,6 +5,7"))
        before = self.our_patch()
        code, out = self.run_check("--refresh")
        self.assertEqual(code, 1)
        self.assertIn("with fuzz", out)
        self.assertEqual(self.our_patch(), before)

    def test_refresh_leaves_a_rejected_hunk_to_a_person(self):
        self.moved(page=self.MOVED.replace("e\n", "changed\n"))
        code, out = self.run_check("--refresh")
        self.assertEqual(code, 1)
        self.assertIn("lb/page.patch -> chrome/page.cc: failed", out)
        self.assertEqual(self.our_patch(), self.OURS)

    def test_refresh_leaves_a_hunk_with_two_possible_places_to_a_person(self):
        self.moved(page=self.MOVED + "d\ne\nf\n")
        code, out = self.run_check("--refresh")
        self.assertEqual(code, 1)
        self.assertIn("applies only with fuzz or an offset", out)
        self.assertEqual(self.our_patch(), self.OURS)

    def test_refresh_never_rewrites_a_platform_patch(self):
        self.platform_series({"p/tool.patch": patch("build/tool.gn", ["one", "two", "three"], "TWO")})
        self.tarball({"build/tool.gn": "zero\none\ntwo\nthree\n"})
        before = patch("build/tool.gn", ["one", "two", "three"], "TWO")
        code, out = self.run_check("--refresh")
        self.assertEqual(code, 0, out)
        with open(os.path.join(self.platform, "p/tool.patch")) as f:
            self.assertEqual(f.read(), before)

    # A line that a platform's repo adds above a file's first line: a hunk at line 1 then applies
    # only at an offset there.
    def top(self, target):
        return f"--- a/{target}\n+++ b/{target}\n@@ -1,3 +1,4 @@\n+top\n a\n b\n c\n"

    def test_the_platforms_are_the_entries_in_desktop_platforms(self):
        self.other_platform()
        write(os.path.join(self.desktop, "platforms", "README.md"), "not an entry\n")
        self.assertEqual(check_patches.desktop_platforms(), ["other", "test"])

    def test_without_a_platform_every_platform_is_checked(self):
        self.platform_series({})
        self.other_platform()
        code, out = self.run_check(platform=None)
        self.assertEqual(code, 0, out)
        self.assertIn("other: OK, 1 patches apply cleanly to 1 files\n", out)
        self.assertIn("test: OK, 1 patches apply cleanly to 1 files\n", out)

    def test_one_platforms_problem_fails_the_run_once_every_platform_is_checked(self):
        self.platform_series({})
        self.other_platform({"p/top.patch": self.top("chrome/page.cc")})
        code, out = self.run_check(platform=None)
        self.assertEqual(code, 1)
        self.assertIn("other: lb/page.patch -> chrome/page.cc: applies only with fuzz or an offset",
                      out)
        self.assertIn("other: 1 problem(s)", out)
        self.assertIn("test: OK, 1 patches apply cleanly to 1 files", out)
        self.assertIn("problems on other", out)
        self.assertEqual(self.our_patch(), patch("chrome/page.cc", ["a", "b", "c"], "B"))

    def test_a_platforms_own_patch_is_checked_and_refreshed_with_its_platform(self):
        # Our [other] patch was written before the other platform's repo added a line above its
        # hunk: a check or refresh of the test platform alone never sees it.
        self.tarball({"build/tool.gn": "one\ntwo\nthree\n", "chrome/page.cc": "a\nb\nc\n",
                      "chrome/other.cc": "a\nb\nc\n"})
        self.platform_series({})
        self.other_platform({"p/top.patch": self.top("chrome/other.cc")})
        write(os.path.join(self.desktop, "patches", "series"),
              "lb/page.patch\nlb/other-ui.patch   # [other] its window buttons\n")
        stale = patch("chrome/other.cc", ["a", "b", "c"], "B")
        other_ui = os.path.join(self.desktop, "patches", "lb", "other-ui.patch")
        write(other_ui, stale)

        code, out = self.run_check("--refresh")
        self.assertEqual(code, 0, out)
        self.assertNotIn("refreshed", out)
        self.assertEqual(read(other_ui), stale)
        code, out = self.run_check(platform=None)
        self.assertEqual(code, 1)
        self.assertIn("other: lb/other-ui.patch -> chrome/other.cc: applies only with fuzz or an "
                      "offset", out)

        code, out = self.run_check("--refresh", platform=None)
        self.assertEqual(code, 0, out)
        self.assertIn("other: refreshed lb/other-ui.patch -> chrome/other.cc\n", out)
        self.assertEqual(read(other_ui), stale.replace("-1,3 +1,3", "-2,3 +2,3"))
        self.assertEqual(self.our_patch(), patch("chrome/page.cc", ["a", "b", "c"], "B"))
        code, out = self.run_check(platform=None)
        self.assertEqual(code, 0, out)

    def test_keep_holds_each_platforms_base_and_result(self):
        self.platform_series({})
        tool = patch("build/tool.gn", ["one", "two", "three"], "TWO")
        self.other_platform({"p/tool.patch": tool})
        keep = os.path.join(self.root, "keep")
        code, out = self.run_check("--keep", keep, platform=None)
        self.assertEqual(code, 0, out)
        # The platform's own patch is in its base; ours only in the result.
        self.assertEqual(read(os.path.join(keep, "other", "base", "build", "tool.gn")),
                         "one\nTWO\nthree\n")
        self.assertEqual(read(os.path.join(keep, "test", "base", "chrome", "page.cc")), "a\nb\nc\n")
        self.assertEqual(read(os.path.join(keep, "test", "patched", "chrome", "page.cc")),
                         "a\nB\nc\n")
        # Only the files the test platform's series touch.
        self.assertFalse(os.path.exists(os.path.join(keep, "test", "base", "build", "tool.gn")))

    def test_an_unknown_platform_is_refused(self):
        code, out = self.run_check(platform="nope")
        self.assertEqual(code, 1)
        self.assertIn("no desktop platform 'nope'", out)
        code, out = self.run_check(platform="desktop/platforms/test.sh")   # a path, not a name
        self.assertEqual(code, 1)
        self.assertIn("no desktop platform 'desktop/platforms/test.sh'", out)

    def test_no_platform_entries_is_an_error(self):
        os.remove(os.path.join(self.desktop, "platforms", "test.sh"))
        code, out = self.run_check(platform=None)
        self.assertEqual(code, 1)
        self.assertIn("no desktop platform entries", out)

    # The clones in third_party must be at the pins, as fetch.sh leaves them: a developer's Mac
    # has fetched only macOS, and a clone left from before a bump is at the old tag.
    def test_a_platform_without_a_clone_is_its_problem_and_the_others_are_checked(self):
        self.platform_series({})
        self.other_platform(cloned=False)
        code, out = self.run_check(platform=None)
        self.assertEqual(code, 1)
        self.assertIn("other: no clone of ug-other at ", out)
        self.assertIn("git clone --depth 1 --branch 1.0.0.0-1.1 https://example.invalid/ug-other ",
                      out)
        self.assertIn("other: 1 problem(s)\n", out)
        self.assertIn("test: OK, 1 patches apply cleanly to 1 files", out)
        self.assertIn("problems on other (above)", out)

    def test_a_platform_clone_at_another_tag_is_its_problem(self):
        self.platform_series({})
        self.other_platform(tag="1.0.0.0-1")   # the release before
        code, out = self.run_check(platform=None)
        self.assertEqual(code, 1)
        self.assertRegex(out, r"other: \S*ug-other is not at the pinned tag 1\.0\.0\.0-1\.1: "
                              r"delete it and run git clone --depth 1 --branch 1\.0\.0\.0-1\.1 ")
        self.assertIn("test: OK", out)

    def test_a_core_clone_at_another_tag_stops_the_run(self):
        self.platform_series({})
        core = os.path.join(self.desktop, "third_party", "ungoogled-chromium")
        subprocess.run(["git", "-C", core, "tag", "-d", "1.0.0.0-2"], check=True, capture_output=True)
        code, out = self.run_check()
        self.assertEqual(code, 1)
        self.assertIn("ungoogled-chromium is not at the pinned tag 1.0.0.0-2", out)
        self.assertNotIn("test:", out)

    def test_a_platform_repos_failing_patches_are_its_problems_and_the_others_are_checked(self):
        self.platform_series({})
        self.other_platform({"p/tool.patch": patch("build/tool.gn", ["one", "old", "three"], "TWO"),
                             "p/tool2.patch": patch("build/tool.gn", ["one", "older", "three"], "2")})
        code, out = self.run_check(platform=None)
        self.assertEqual(code, 1)
        self.assertIn("other: ug-other's patches failed", out)
        self.assertIn("other: p/tool.patch -> build/tool.gn: failed", out)
        self.assertIn("other: p/tool2.patch -> build/tool.gn: failed", out)
        self.assertIn("other: 3 problem(s)\n", out)
        self.assertNotIn("chromium/patches/series, desktop/patches/series", out)
        self.assertIn("test: OK, 1 patches apply cleanly to 1 files", out)

    def test_a_failing_core_patch_is_each_platforms_problem(self):
        self.platform_series({})
        self.other_platform()
        core = os.path.join(self.desktop, "third_party", "ungoogled-chromium", "patches")
        write(os.path.join(core, "series"), "c/page.patch\n")
        write(os.path.join(core, "c", "page.patch"), patch("chrome/page.cc", ["a", "old", "c"], "x"))
        code, out = self.run_check(platform=None)
        self.assertEqual(code, 1)
        self.assertIn("other: ungoogled-chromium's own patches failed", out)
        self.assertIn("test: ungoogled-chromium's own patches failed", out)
        self.assertIn("problems on other, test (above)", out)

    def test_a_refresh_over_platforms_checks_them_all_again_as_the_patches_end_up(self):
        # The other repo adds a line above our untagged hunk and the test repo doesn't, so each
        # platform's refresh undoes the other's: the run must not pass on the first platform's
        # OK.
        self.platform_series({})
        self.other_platform({"p/top.patch": self.top("chrome/page.cc")})
        code, out = self.run_check("--refresh", platform=None)
        self.assertEqual(code, 1)
        self.assertIn("other: refreshed lb/page.patch -> chrome/page.cc\n", out)
        self.assertIn("test: refreshed lb/page.patch -> chrome/page.cc\n", out)
        self.assertIn("2 refreshed: checking every platform again as the patches are now\n", out)
        self.assertIn("other: lb/page.patch -> chrome/page.cc: applies only with fuzz or an offset",
                      out)
        self.assertIn("problems on other (above)", out)

    def test_patch_path_takes_the_first_folder_that_has_it(self):
        a, b = os.path.join(self.root, "a"), os.path.join(self.root, "b")
        write(os.path.join(b, "x.patch"), "")
        write(os.path.join(b, "y.patch"), "")
        write(os.path.join(a, "y.patch"), "")
        self.assertEqual(check_patches.patch_path([a, b], "x.patch"), os.path.join(b, "x.patch"))
        self.assertEqual(check_patches.patch_path([a, b], "y.patch"), os.path.join(a, "y.patch"))
        self.assertEqual(check_patches.patch_path([a, b], "z.patch"), os.path.join(b, "z.patch"))


class RepositoryTest(unittest.TestCase):
    def test_our_platforms_pinned_tags_and_carried_copies_agree(self):
        # The check fetch.sh runs, through check_patches.py, on our own entries and carried copies.
        platforms = os.path.join(check_patches.DESKTOP, "platforms")
        for name in sorted(n[:-3] for n in os.listdir(platforms) if n.endswith(".sh")):
            with self.subTest(platform=name):
                self.assertIsNone(check_patches.platform_tag_problem(name))


if __name__ == "__main__":
    unittest.main()
