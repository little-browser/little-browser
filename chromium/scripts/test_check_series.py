# This Source Code Form is subject to the terms of the Mozilla Public
# License, v. 2.0. If a copy of the MPL was not distributed with this
# file, You can obtain one at https://mozilla.org/MPL/2.0/.
"""Tests for check_series.py, and for check_patches.py's series reading."""

import atexit
import os
import shutil
import sys
import tempfile
import textwrap
import unittest
from unittest import mock

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import check_patches  # noqa: E402
import check_series  # noqa: E402


def patch_for(*paths):
    return "".join(
        f"--- a/{p}\n+++ b/{p}\n@@ -1 +1 @@\n-old\n+new\n" for p in paths)


class Tree:
    """A patches folder: a series and its patch files."""

    def __init__(self, series, patches):
        self.dir = tempfile.mkdtemp(prefix="lb-series-")
        atexit.register(shutil.rmtree, self.dir, True)
        with open(os.path.join(self.dir, "series"), "w") as f:
            f.write(textwrap.dedent(series))
        for name, text in patches.items():
            path = os.path.join(self.dir, name)
            os.makedirs(os.path.dirname(path), exist_ok=True)
            with open(path, "w") as f:
                f.write("# why\n\n" + text)

    def desktop(self, platforms=("mac",)):
        return check_series.check_tree(self.dir, list(platforms), check_series.desktop_layer)

    def android(self):
        return check_series.check_tree(self.dir, [], check_series.android_layer)

    def shared(self):
        return check_series.check_tree(self.dir, ["mac", "android", "desktop"],
                                       check_series.shared_layer, only="engine")


class ReadSeriesTest(unittest.TestCase):
    def test_tags_and_comments(self):
        tree = Tree("""\
            # header comment
            lb/a.patch   # for every platform
            lb/b.patch   # [mac] macOS only

            lb/c.patch
            lb/d.patch   # [linux] Linux only, with [brackets] later
            """, {})
        path = os.path.join(tree.dir, "series")
        self.assertEqual(check_patches.read_series(path), [
            ("lb/a.patch", None), ("lb/b.patch", "mac"), ("lb/c.patch", None),
            ("lb/d.patch", "linux")])
        self.assertEqual([n for n, _ in check_patches.read_series(path, "mac")],
                         ["lb/a.patch", "lb/b.patch", "lb/c.patch"])
        self.assertEqual([n for n, _ in check_patches.read_series(path, "linux")],
                         ["lb/a.patch", "lb/c.patch", "lb/d.patch"])

    def test_desktop_tag_is_every_desktop_platform(self):
        tree = Tree("""\
            a.patch   # [desktop] every desktop platform
            b.patch   # [android] its Android twin
            c.patch
            """, {})
        path = os.path.join(tree.dir, "series")
        for platform in ("mac", "linux", "win"):
            self.assertEqual([n for n, _ in check_patches.read_series(path, platform)],
                             ["a.patch", "c.patch"])
        self.assertEqual([n for n, _ in check_patches.read_series(path, "android")],
                         ["b.patch", "c.patch"])

    def test_tag_only_at_the_start_of_the_reason(self):
        tree = Tree("lb/a.patch  # a reason that mentions [mac] later\n", {})
        self.assertEqual(check_patches.read_series(os.path.join(tree.dir, "series")),
                         [("lb/a.patch", None)])

    def test_platform_pins(self):
        self.assertEqual(check_patches.platform_pins("mac")["repo"], "ungoogled-chromium-macos")


class DesktopTreeTest(unittest.TestCase):
    def test_clean(self):
        tree = Tree("""\
            lb/engine.patch
            lb/engine-ui.patch
            lb/mac.patch   # [mac] anything goes on its own platform
            """, {
                "lb/engine.patch": patch_for("chrome/browser/ui/tabs/tab_strip_model.cc",
                                             "chrome/app/generated_resources.grd"),
                "lb/engine-ui.patch": patch_for("chrome/browser/ui/views/tabs/tab_view.cc",
                                                "chrome/browser/resources/settings/a.ts",
                                                "chrome/app/settings_strings.grdp"),
                "lb/mac.patch": patch_for("chrome/browser/ui/cocoa/x.mm",
                                          "chrome/common/chrome_paths.cc"),
            })
        self.assertEqual(tree.desktop(), [])

    def test_mixed_layers(self):
        tree = Tree("lb/both.patch\n", {
            "lb/both.patch": patch_for("components/page_info/page_info.h",
                                       "chrome/browser/ui/views/page_info/view.cc")})
        [error] = tree.desktop()
        self.assertIn("lb/both.patch: mixes engine and view code", error)
        self.assertIn("view: chrome/browser/ui/views/page_info/view.cc", error)

    def test_webui_handlers_are_view_code(self):
        tree = Tree("lb/both.patch\n", {
            "lb/both.patch": patch_for("chrome/browser/ui/webui/settings/handler.cc",
                                       "chrome/browser/chrome_browser_main.cc")})
        self.assertIn("mixes engine and view code", tree.desktop()[0])

    def test_strings_go_with_either(self):
        tree = Tree("lb/a.patch\nlb/b.patch\n", {
            "lb/a.patch": patch_for("components/x.cc", "components/x_strings.grdp"),
            "lb/b.patch": patch_for("ui/views/x.cc", "chrome/app/x.grd")})
        self.assertEqual(tree.desktop(), [])

    def test_platform_files_need_their_tag(self):
        tree = Tree("lb/a.patch\nlb/b.patch  # [mac] fine\nlb/c.patch\n", {
            "lb/a.patch": patch_for("chrome/browser/app_controller_mac.mm"),
            "lb/b.patch": patch_for("chrome/browser/mac/initial_prefs.mm"),
            "lb/c.patch": patch_for("chrome/browser/foo_win.cc")})
        errors = tree.desktop()
        self.assertEqual(len(errors), 2, errors)
        self.assertIn("lb/a.patch: touches mac-only files", errors[0])
        self.assertIn("tag it [mac]", errors[0])
        self.assertIn("lb/c.patch: touches win-only files", errors[1])

    def test_unknown_tag(self):
        tree = Tree("lb/a.patch  # [beos] no such platform\n", {
            "lb/a.patch": patch_for("components/x.cc")})
        self.assertEqual(tree.desktop(), [
            "lb/a.patch: tagged [beos], not a platform here (known: mac)"])

    def test_missing_and_unlisted(self):
        tree = Tree("lb/listed.patch\nlb/gone.patch\n", {
            "lb/listed.patch": patch_for("components/x.cc"),
            "lb/stray.patch": patch_for("components/y.cc")})
        errors = tree.desktop()
        self.assertIn("lb/stray.patch: not in", errors[0])
        self.assertEqual(errors[1], "lb/gone.patch: in the series but missing")


class AndroidTreeTest(unittest.TestCase):
    def test_java_and_native_apart(self):
        tree = Tree("a.patch\nb.patch\n", {
            "a.patch": patch_for("components/x.cc", "chrome/browser/y.h"),
            "b.patch": patch_for("chrome/android/java/src/A.java")})
        self.assertEqual(tree.android(), [])

    def test_java_and_native_mixed(self):
        tree = Tree("a.patch\n", {
            "a.patch": patch_for("components/x.cc", "chrome/android/java/src/A.java")})
        self.assertIn("a.patch: mixes Java and native code", tree.android()[0])

    def test_android_files_need_no_tag(self):
        tree = Tree("a.patch\n", {"a.patch": patch_for("chrome/browser/android/tab_android.cc")})
        self.assertEqual(tree.android(), [])

    def test_no_platform_tags(self):
        tree = Tree("a.patch  # [mac] no platforms on Android\n", {
            "a.patch": patch_for("components/x.cc")})
        self.assertIn("not a platform here (known: none)", tree.android()[0])


class SharedSeriesTest(unittest.TestCase):
    def test_engine_and_strings(self):
        tree = Tree("a.patch\n", {
            "a.patch": patch_for("components/x.cc", "chrome/browser/x.cc", "chrome/app/x.grdp")})
        self.assertEqual(tree.shared(), [])

    def test_view_code_goes_to_desktop(self):
        tree = Tree("a.patch\n", {"a.patch": patch_for("chrome/browser/ui/views/x.cc")})
        self.assertEqual(tree.shared(), [
            "a.patch: view code (chrome/browser/ui/views/x.cc) in a shared patch; it goes in "
            "desktop/patches"])

    def test_java_goes_to_android(self):
        tree = Tree("a.patch\n", {"a.patch": patch_for("chrome/android/java/src/A.java")})
        self.assertIn(
            "a.patch: Java code (chrome/android/java/src/A.java) in a shared patch; it goes in "
            "android/patches", tree.shared())

    def test_android_tag(self):
        # A shared patch whose bases differ: the desktop's copy and its [android] twin.
        tree = Tree("a.patch  # [desktop] the tarball's base\n"
                    "a-android.patch  # [android] Android's base differs\n", {
                        "a.patch": patch_for("components/x.cc"),
                        "a-android.patch": patch_for("components/x.cc")})
        self.assertEqual(tree.shared(), [])

    def test_tagged_patches_hold_engine_code_too(self):
        tree = Tree("a.patch  # [mac]\nb.patch  # [android]\n", {
            "a.patch": patch_for("chrome/browser/ui/cocoa/x.mm"),
            "b.patch": patch_for("chrome/android/java/src/B.java")})
        self.assertEqual(tree.shared(), [
            "a.patch: view code (chrome/browser/ui/cocoa/x.mm) in a shared patch; it goes in "
            "desktop/patches",
            "b.patch: Java code (chrome/android/java/src/B.java) in a shared patch; it goes in "
            "android/patches"])

    def test_android_files_need_their_tag(self):
        tree = Tree("a.patch\nb.patch  # [android]\n", {
            "a.patch": patch_for("chrome/browser/android/tab_android.cc"),
            "b.patch": patch_for("chrome/browser/android/tab_android.cc")})
        errors = tree.shared()
        self.assertEqual(len(errors), 1)
        self.assertIn("a.patch: touches android-only files", errors[0])

    def test_platform_files_still_tagged(self):
        tree = Tree("a.patch\n", {"a.patch": patch_for("chrome/browser/x_mac.mm")})
        self.assertIn("touches mac-only files", tree.shared()[0])


class OrderTest(unittest.TestCase):
    """check_order: a file reaches each patch with the same earlier patches on every platform."""

    def order(self, series, patches):
        tree = Tree(series, patches)
        return check_series.check_order(check_series.platform_order(
            {p: [("d", tree.dir)] for p in ("mac", "linux")}))

    def test_a_platform_patch_before_a_shared_one_on_its_file(self):
        errors = self.order("a.patch # [mac] x\nb.patch\n",
                            {"a.patch": patch_for("chrome/x.cc"), "b.patch": patch_for("chrome/x.cc")})
        self.assertEqual(errors, ["d/b.patch: chrome/x.cc reaches it with other patches on each "
                                  "platform (linux: after none; mac: after d/a.patch); "
                                  "move d/a.patch after it"])

    def test_a_platform_patch_after_the_shared_ones(self):
        self.assertEqual(self.order("b.patch\na.patch # [mac] x\n",
                                    {"a.patch": patch_for("chrome/x.cc"),
                                     "b.patch": patch_for("chrome/x.cc")}), [])

    def test_a_platform_patch_on_other_files(self):
        self.assertEqual(self.order("a.patch # [mac] x\nb.patch\n",
                                    {"a.patch": patch_for("chrome/x.cc"),
                                     "b.patch": patch_for("chrome/y.cc")}), [])

    def test_two_platforms_patches_on_one_file(self):
        # No platform applies both, so each sees only the shared one before it.
        self.assertEqual(self.order("s.patch\na.patch # [mac] x\nb.patch # [linux] y\n",
                                    {"s.patch": patch_for("chrome/x.cc"),
                                     "a.patch": patch_for("chrome/x.cc"),
                                     "b.patch": patch_for("chrome/x.cc")}), [])

    def test_a_platform_patch_before_its_own_platforms_patch(self):
        self.assertEqual(self.order("a.patch # [mac] x\nb.patch # [mac] y\n",
                                    {"a.patch": patch_for("chrome/x.cc"),
                                     "b.patch": patch_for("chrome/x.cc")}), [])

    def test_a_file_in_two_sections_of_one_patch(self):
        # Two concatenated diffs of one file apply fine; the patch isn't an earlier patch of its own.
        self.assertEqual(self.order("a.patch # [mac] x\nb.patch\n",
                                    {"a.patch": patch_for("chrome/y.cc"),
                                     "b.patch": patch_for("chrome/x.cc", "chrome/x.cc")}), [])
        self.assertEqual(len(self.order("a.patch # [mac] x\nb.patch\n",
                                        {"a.patch": patch_for("chrome/x.cc"),
                                         "b.patch": patch_for("chrome/x.cc", "chrome/x.cc")})), 1)

    def test_a_missing_entry_is_left_to_check_tree(self):
        self.assertEqual(self.order("gone.patch # [mac] x\nb.patch\n",
                                    {"b.patch": patch_for("chrome/x.cc")}), [])

    def test_desktop_tags_pick_the_platforms(self):
        # [desktop] is every desktop platform, [android] Android alone, as the builds read them.
        shared = Tree("a.patch # [desktop] x\nb.patch # [android] y\nc.patch # [mac] z\nd.patch\n",
                      {n: patch_for("chrome/x.cc") for n in ("a.patch", "b.patch", "c.patch", "d.patch")})
        applied = check_series.platform_order(
            {p: [("s", shared.dir)] for p in ("mac", "linux", "android")})
        names = {p: [n for _, n, _ in patches] for p, patches in applied.items()}
        self.assertEqual(names, {"mac": ["a.patch", "c.patch", "d.patch"],
                                 "linux": ["a.patch", "d.patch"],
                                 "android": ["b.patch", "d.patch"]})

    def test_a_shared_series_patch_for_one_desktop_platform_before_a_desktop_patch(self):
        # The shared series always applies first, so its patch moves into the desktop series.
        shared = Tree("a.patch # [mac] x\n", {"a.patch": patch_for("chrome/x.cc")})
        desktop = Tree("b.patch\n", {"b.patch": patch_for("chrome/x.cc")})
        trees = {p: [("s", shared.dir), ("d", desktop.dir)] for p in ("mac", "linux")}
        errors = check_series.check_order(check_series.platform_order(trees))
        self.assertEqual(len(errors), 1)
        self.assertTrue(errors[0].startswith("d/b.patch: "), errors[0])
        self.assertTrue(errors[0].endswith("; move s/a.patch into d after it"), errors[0])

    def test_our_trees_are_every_desktop_platform_shared_series_first(self):
        trees = check_series.our_platform_trees()
        self.assertEqual(sorted(trees), check_series.desktop_platforms())
        self.assertIn("linux", trees)
        self.assertIn("mac", trees)
        for folders in trees.values():
            self.assertEqual([label for label, _ in folders], ["chromium/patches", "desktop/patches"])

    def test_the_repository_check_reports_the_order(self):
        tree = Tree("a.patch # [mac] x\nb.patch\n",
                    {"a.patch": patch_for("chrome/x.cc"), "b.patch": patch_for("chrome/x.cc")})
        trees = {p: [("d", tree.dir)] for p in ("mac", "linux")}
        with mock.patch.object(check_series, "our_platform_trees", return_value=trees):
            errors = check_series.check_repository()
        self.assertEqual([e for e in errors if e.startswith("d/b.patch: ")], errors)
        self.assertEqual(len(errors), 1)


class RepositoryTest(unittest.TestCase):
    def test_our_series_are_layered(self):
        self.assertEqual(check_series.check_repository(), [])

    def test_shared_series_is_not_empty(self):
        series = os.path.join(check_series.REPO, "chromium", "patches", "series")
        self.assertTrue(check_patches.read_series(series))


if __name__ == "__main__":
    unittest.main()
