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

        write(os.path.join(self.chromium, "VERSIONS"), f"CHROMIUM_VERSION={VERSION}\n")
        write(os.path.join(self.desktop, "platforms", "test.sh"), 'PLATFORM_REPO="ug-test"\n')
        write(os.path.join(self.desktop, "patches", "ungoogled-exclude.txt"), "")
        # The tarball: a file only the platform's patches touch, and one ours touch.
        files = {"build/tool.gn": "one\ntwo\nthree\n", "chrome/page.cc": "a\nb\nc\n"}
        src = os.path.join(self.root, "tarball-src", f"chromium-{VERSION}")
        for rel, text in files.items():
            write(os.path.join(src, rel), text)
        cache = os.path.join(self.desktop, "build", "download_cache")
        os.makedirs(cache)
        with tarfile.open(os.path.join(cache, f"chromium-{VERSION}-lite.tar.xz"), "w:xz") as tar:
            tar.add(src, arcname=f"chromium-{VERSION}")
        # ungoogled-chromium's core series changes nothing here.
        write(os.path.join(self.desktop, "third_party", "ungoogled-chromium", "patches", "series"), "")
        self.platform = os.path.join(self.desktop, "third_party", "ug-test", "patches")
        self.carried = os.path.join(self.desktop, "carried", "test", "patches")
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

    def run_check(self):
        argv, out, err = sys.argv, io.StringIO(), io.StringIO()
        sys.argv = ["check_patches.py", "--platform", "test"]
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

    def test_patch_path_takes_the_first_folder_that_has_it(self):
        a, b = os.path.join(self.root, "a"), os.path.join(self.root, "b")
        write(os.path.join(b, "x.patch"), "")
        write(os.path.join(b, "y.patch"), "")
        write(os.path.join(a, "y.patch"), "")
        self.assertEqual(check_patches.patch_path([a, b], "x.patch"), os.path.join(b, "x.patch"))
        self.assertEqual(check_patches.patch_path([a, b], "y.patch"), os.path.join(a, "y.patch"))
        self.assertEqual(check_patches.patch_path([a, b], "z.patch"), os.path.join(b, "z.patch"))


if __name__ == "__main__":
    unittest.main()
