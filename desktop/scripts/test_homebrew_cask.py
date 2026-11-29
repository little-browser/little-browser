# This Source Code Form is subject to the terms of the Mozilla Public
# License, v. 2.0. If a copy of the MPL was not distributed with this
# file, You can obtain one at https://mozilla.org/MPL/2.0/.
"""Tests for homebrew_cask.py: python3 -I -m unittest discover -s desktop/scripts"""

import io
import os
import re
import tempfile
import unittest
from contextlib import redirect_stderr, redirect_stdout

import homebrew_cask

HOST = "https://downloads.littlebrowser.app"


def disk_image(version, arch, minimum="13.0", platform="macos", updater=True):
    """A file in releases.json; `updater` False: a download-only build (no `update`)."""
    f = {"platform": platform, "arch": arch, "size": 1, "sha256": "sha-%s-%s" % (version, arch),
         "url": "%s/%s/LittleBrowser-%s-%s-%s.dmg" % (HOST, version, version, platform, arch)}
    if updater:
        f["update"] = {"url": "", "bundle_version": "", "ed_signature": "",
                       "minimum_system_version": minimum}
    return f


def release(version, *files):
    return {"version": version, "date": "2026-11-28", "channel": "beta", "files": list(files)}


def cask(*releases):
    return homebrew_cask.cask({"releases": list(releases)}, HOST)


def block(text, brew_arch):
    """The on_arm / on_intel block's version and sha256, or None."""
    m = re.search(r'  on_%s do\n    version "([^"]+)"\n    sha256 "([^"]+)"\n  end\n'
                  % brew_arch, text)
    return m and m.groups()


class CaskTest(unittest.TestCase):
    def test_one_architecture_only_requires_it(self):
        text = cask(release("157.0.8103.78-5", disk_image("157.0.8103.78-5", "arm64")))
        self.assertEqual(block(text, "arm"), ("157.0.8103.78-5", "sha-157.0.8103.78-5-arm64"))
        self.assertIsNone(block(text, "intel"))
        self.assertIn("  depends_on arch: :arm64\n", text)

    def test_only_intel_requires_x86_64(self):
        text = cask(release("157.0.8103.78-5", disk_image("157.0.8103.78-5", "x64")))
        self.assertEqual(block(text, "intel"), ("157.0.8103.78-5", "sha-157.0.8103.78-5-x64"))
        self.assertIsNone(block(text, "arm"))
        self.assertIn("  depends_on arch: :x86_64\n", text)

    def test_both_architectures_need_no_arch_dependency(self):
        v = "157.0.8103.78-5"
        text = cask(release(v, disk_image(v, "arm64"), disk_image(v, "x64")))
        self.assertEqual(block(text, "arm"), (v, "sha-%s-arm64" % v))
        self.assertEqual(block(text, "intel"), (v, "sha-%s-x64" % v))
        self.assertNotIn("depends_on arch", text)
        self.assertLess(text.index("on_arm"), text.index("on_intel"))

    def test_each_architecture_gets_its_newest_release(self):
        text = cask(release("157.0.8103.78-5", disk_image("157.0.8103.78-5", "arm64")),
                    release("157.0.8103.78-4", disk_image("157.0.8103.78-4", "arm64"),
                            disk_image("157.0.8103.78-4", "x64")))
        self.assertEqual(block(text, "arm")[0], "157.0.8103.78-5")
        self.assertEqual(block(text, "intel")[0], "157.0.8103.78-4")

    def test_newest_by_version_not_list_order(self):
        # -10 is newer than -9, and listed after it.
        text = cask(release("157.0.8103.78-9", disk_image("157.0.8103.78-9", "arm64")),
                    release("157.0.8103.78-10", disk_image("157.0.8103.78-10", "arm64")))
        self.assertEqual(block(text, "arm")[0], "157.0.8103.78-10")

    # The cask says the browser updates itself, so it offers only builds with the updater.
    def test_a_download_only_build_is_never_offered(self):
        text = cask(release("157.0.8103.78-6",
                            disk_image("157.0.8103.78-6", "arm64", updater=False)),
                    release("157.0.8103.78-5", disk_image("157.0.8103.78-5", "arm64")))
        self.assertEqual(block(text, "arm")[0], "157.0.8103.78-5")
        self.assertIn("  auto_updates true\n", text)
        with self.assertRaisesRegex(homebrew_cask.CaskError, "no macOS build with the updater"):
            cask(release("157.0.8103.78-1", disk_image("157.0.8103.78-1", "arm64", updater=False)))

    def test_other_platforms_are_ignored(self):
        v = "157.0.8103.78-5"
        text = cask(release(v, disk_image(v, "arm64", platform="android"),
                            disk_image(v, "x64")))
        self.assertIsNone(block(text, "arm"))
        with self.assertRaisesRegex(homebrew_cask.CaskError, "no macOS build"):
            cask(release(v, disk_image(v, "arm64", platform="android")))
        with self.assertRaisesRegex(homebrew_cask.CaskError, "no macOS build"):
            cask()

    def test_url_is_versioned_and_where_the_file_is(self):
        text = cask(release("157.0.8103.78-5", disk_image("157.0.8103.78-5", "arm64")))
        self.assertIn('  arch arm: "arm64", intel: "x64"\n', text)
        self.assertIn('  url "%s/#{version}/LittleBrowser-#{version}-macos-#{arch}.dmg"\n' % HOST,
                      text)
        moved = disk_image("157.0.8103.78-5", "arm64")
        moved["url"] = HOST + "/elsewhere.dmg"
        with self.assertRaisesRegex(homebrew_cask.CaskError, "elsewhere.dmg"):
            cask(release("157.0.8103.78-5", moved))

    def test_a_file_without_its_checksum_or_minimum_stops(self):
        f = disk_image("157.0.8103.78-5", "arm64")
        del f["sha256"]
        with self.assertRaisesRegex(homebrew_cask.CaskError, "no sha256"):
            cask(release("157.0.8103.78-5", f))
        f = disk_image("157.0.8103.78-5", "arm64", minimum="")
        with self.assertRaisesRegex(homebrew_cask.CaskError, "no minimum_system_version"):
            cask(release("157.0.8103.78-5", f))

    # One requirement for the whole cask: the oldest macOS any offered build runs on, as
    # Homebrew asks, so the architecture a release behind isn't held to the newer one's.
    def test_macos_requirement_is_the_oldest_minimum(self):
        text = cask(release("157.0.8103.78-6", disk_image("157.0.8103.78-6", "arm64", "14.2")),
                    release("157.0.8103.78-5", disk_image("157.0.8103.78-5", "x64", "12.0")))
        self.assertIn("  depends_on macos: :monterey\n", text)
        self.assertEqual(text.count("depends_on macos"), 1)
        text = cask(release("157.0.8103.78-5", disk_image("157.0.8103.78-5", "arm64", "26.0")))
        self.assertIn("  depends_on macos: :tahoe\n", text)

    def test_an_unknown_macos_version_stops(self):
        with self.assertRaisesRegex(homebrew_cask.CaskError, "macOS 27.0"):
            cask(release("157.0.8103.78-5", disk_image("157.0.8103.78-5", "arm64", "27.0")))
        with self.assertRaisesRegex(homebrew_cask.CaskError, "isn't a macOS version"):
            cask(release("157.0.8103.78-5", disk_image("157.0.8103.78-5", "arm64", "next")))

    def test_the_browser_updates_itself(self):
        text = cask(release("157.0.8103.78-5", disk_image("157.0.8103.78-5", "arm64")))
        self.assertIn("  auto_updates true\n", text)
        self.assertIn('  app "Little Browser.app"\n', text)
        self.assertIn('    url "%s/releases.json"\n' % HOST, text)
        # livecheck finds what the cask would offer: builds with the updater.
        self.assertIn('file["arch"] == arch && file["update"]', text)

    def test_zap_removes_the_data_folder_sorted(self):
        text = cask(release("157.0.8103.78-5", disk_image("157.0.8103.78-5", "arm64")))
        paths = re.findall(r'^    "(~/Library/[^"]+)",$', text, re.M)
        self.assertIn("~/Library/Application Support/Little Browser", paths)
        self.assertIn("~/Library/Preferences/app.littlebrowser.LittleBrowser.plist", paths)
        self.assertEqual(paths, sorted(paths, key=str.lower))
        self.assertEqual(len(paths), len(homebrew_cask.ZAP))

    def test_starts_with_the_licence_and_ends_with_end(self):
        text = cask(release("157.0.8103.78-5", disk_image("157.0.8103.78-5", "arm64")))
        self.assertTrue(text.startswith("# This Source Code Form is subject to the terms"))
        self.assertIn('\ncask "little-browser" do\n', text)
        self.assertTrue(text.endswith("\nend\n"))

    def test_ruby_strings_are_escaped(self):
        self.assertEqual(homebrew_cask._ruby('a"b\\c#{d}'), '"a\\"b\\\\c\\#{d}"')


class TapVersionsTest(unittest.TestCase):
    def test_reads_what_a_generated_cask_offers(self):
        text = cask(release("157.0.8103.78-6", disk_image("157.0.8103.78-6", "arm64")),
                    release("157.0.8103.78-5", disk_image("157.0.8103.78-5", "x64")))
        self.assertEqual(homebrew_cask.tap_versions(text),
                         {"arm": "157.0.8103.78-6", "intel": "157.0.8103.78-5"})
        self.assertEqual(homebrew_cask.tap_versions(""), {})

    def test_offers_at_least_the_taps_versions(self):
        releases = {"releases": [release("157.0.8103.78-10",
                                         disk_image("157.0.8103.78-10", "arm64"))]}
        at_least = homebrew_cask.offers_at_least
        self.assertTrue(at_least(releases, {}))
        self.assertTrue(at_least(releases, {"arm": "157.0.8103.78-9"}))
        self.assertTrue(at_least(releases, {"arm": "157.0.8103.78-10"}))
        self.assertFalse(at_least(releases, {"arm": "157.0.8103.78-11"}))
        self.assertFalse(at_least(releases, {"arm": "157.0.8103.78-9",
                                             "intel": "157.0.8103.78-9"}))


class MainTest(unittest.TestCase):
    V = "157.0.8103.78-5"

    def setUp(self):
        self.listed = {"releases": [release(self.V, disk_image(self.V, "arm64"))]}

    def run_main(self, argv, answers, **env):
        """main() with releases.json read from `answers` in turn (the last one repeats)."""
        reads, slept = [], []

        def fetch(url):
            reads.append(url)
            return answers[min(len(reads), len(answers)) - 1]
        out, err = io.StringIO(), io.StringIO()
        with redirect_stdout(out), redirect_stderr(err):
            try:
                code = homebrew_cask.main(argv, env=env, fetch=fetch, sleep=slept.append)
            except SystemExit as e:
                code = e.code
        return code, out.getvalue(), reads, slept

    def test_writes_the_cask_from_one_read(self):
        code, out, reads, slept = self.run_main([HOST], [self.listed])
        self.assertEqual(code, 0)
        self.assertEqual(reads, [HOST + "/releases.json"])
        self.assertEqual(slept, [])
        self.assertIn('  url "%s/#{version}/' % HOST, out)

    def test_reads_again_until_releases_json_lists_the_build(self):
        stale = {"releases": [release("157.0.8103.78-4", disk_image("157.0.8103.78-4", "arm64"))]}
        code, out, reads, slept = self.run_main([HOST, self.V, "macos-arm64"],
                                                [stale, stale, self.listed])
        self.assertEqual(code, 0)
        self.assertEqual((len(reads), slept), (3, [30, 30]))
        self.assertIn('version "%s"' % self.V, out)

    # A copy that lists the build but offers less than the tap already has is held back too.
    def test_reads_again_until_it_offers_what_the_tap_has(self):
        newer = {"releases": [release("157.0.8103.78-6", disk_image("157.0.8103.78-6", "x64")),
                              release(self.V, disk_image(self.V, "arm64"))]}
        with tempfile.TemporaryDirectory() as d:
            tap_cask = os.path.join(d, "little-browser.rb")
            with open(tap_cask, "w") as f:
                f.write(homebrew_cask.cask(newer, HOST))
            code, out, reads, slept = self.run_main([HOST, self.V, "macos-arm64", tap_cask],
                                                    [self.listed, newer])
        self.assertEqual(code, 0)
        self.assertEqual(len(reads), 2)
        self.assertIn('version "157.0.8103.78-6"', out)

    def test_gives_up_after_the_wait(self):
        code, out, reads, slept = self.run_main([HOST, "157.0.8103.78-6", "macos-arm64"],
                                                [self.listed], LB_RELEASES_WAIT="60")
        self.assertIn("doesn't list 157.0.8103.78-6's macos-arm64 build", str(code))
        self.assertEqual((out, slept), ("", [30, 30]))

    # A tap with no cask yet (its first publish) asks for nothing more.
    def test_a_tap_without_a_cask_yet(self):
        code, out, reads, slept = self.run_main(
            [HOST, self.V, "macos-arm64", "/nonexistent/little-browser.rb"], [self.listed])
        self.assertEqual((code, len(reads)), (0, 1))

    def test_errors_stop_with_their_reason(self):
        code, out, _, _ = self.run_main([HOST], [{"releases": []}])
        self.assertIn("no macOS build", str(code))
        self.assertEqual(out, "")

        def refused(url):
            raise OSError("connection refused")
        with redirect_stdout(io.StringIO()), self.assertRaises(SystemExit) as e:
            homebrew_cask.main([HOST], env={}, fetch=refused)
        self.assertIn("OSError: connection refused", str(e.exception.code))

    def test_usage(self):
        for argv in ([], [HOST, self.V], ["downloads.littlebrowser.app"]):
            with self.subTest(argv=argv), self.assertRaises(SystemExit):
                homebrew_cask.main(argv, env={})


if __name__ == "__main__":
    unittest.main()
