# This Source Code Form is subject to the terms of the Mozilla Public
# License, v. 2.0. If a copy of the MPL was not distributed with this
# file, You can obtain one at https://mozilla.org/MPL/2.0/.
"""Tests for check_patches.py on a stand-in checkout: a Chromium tarball of a few files,
ungoogled-chromium's core series, a platform repo's series, our carried copies of its patches
(desktop/carried/<platform>/patches) and our own series. The platform's whole series is checked,
with our carried copies in place of its own patches; ours apply on top, strictly."""

import contextlib
import io
import os
import shutil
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
              'PLATFORM_REPO="ug-test"\nPLATFORM_TAG="$UNGOOGLED_TEST_TAG"\n')
        write(os.path.join(self.desktop, "patches", "ungoogled-exclude.txt"), "")
        # The tarball: a file only the platform's patches touch, and one ours touch.
        files = {"build/tool.gn": "one\ntwo\nthree\n", "chrome/page.cc": "a\nb\nc\n"}
        self.tarball(files)
        # ungoogled-chromium's core series changes nothing here.
        write(os.path.join(self.desktop, "third_party", "ungoogled-chromium", "patches", "series"), "")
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
        with open(os.path.join(self.desktop, "patches", "lb", "page.patch")) as f:
            return f.read()

    def run_check(self, *args):
        argv, out, err = sys.argv, io.StringIO(), io.StringIO()
        sys.argv = ["check_patches.py", "--platform", "test", *args]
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
        self.assertIn("OK: 1 patches apply cleanly to 2 files", out)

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
