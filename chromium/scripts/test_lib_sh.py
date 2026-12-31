# This Source Code Form is subject to the terms of the Mozilla Public
# License, v. 2.0. If a copy of the MPL was not distributed with this
# file, You can obtain one at https://mozilla.org/MPL/2.0/.
"""Tests for lib.sh, the helpers of the desktop and Android fetch and build scripts, and for the
desktop platform entries (desktop/platforms/*.sh)."""

import hashlib
import io
import json
import os
import re
import shlex
import shutil
import stat
import subprocess
import sys
import tarfile
import tempfile
import textwrap
import unittest
from unittest import mock

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import check_patches  # noqa: E402

SCRIPTS = os.path.dirname(os.path.abspath(__file__))
REPO = os.path.dirname(os.path.dirname(SCRIPTS))
DESKTOP = os.path.join(REPO, "desktop")
LIB = os.path.join(SCRIPTS, "lib.sh")


# Variables lib.sh reads from the environment: a test sets the ones it needs, so a developer's own
# (a release build's LB_RELEASE, say) doesn't change the results, and a developer's credentials
# never reach a test's output.
LIB_ENV = ("CI", "LB_RELEASE", "CHROMIUM_VERSION", "LB_CC_WRAPPER", "LB_NINJA_FLAGS", "LB_IMDS_URL",
           "SCCACHE_BUCKET", "SCCACHE_IDLE_TIMEOUT", "AWS_ACCESS_KEY_ID", "AWS_SECRET_ACCESS_KEY",
           "AWS_SESSION_TOKEN", "LB_GOOGLE_API_KEY")


def bash(script, env=None, check=True):
    """Runs <script> in bash after sourcing lib.sh, with the scripts' own shell options."""
    full = f"set -euo pipefail\nsource {shlex.quote(LIB)}\n{script}"
    run_env = {k: v for k, v in os.environ.items() if k not in LIB_ENV}
    run_env.update(env or {})
    result = subprocess.run(["bash", "-c", full], capture_output=True, text=True, env=run_env)
    if check and result.returncode != 0:
        raise AssertionError(f"bash failed ({result.returncode}):\n{result.stderr}")
    return result


# Models sccache's server commands as a build uses them: --show-stats always succeeds (it
# starts no server), --start-server fails when the cache is unreachable (UNREACHABLE set), and
# --stop-server fails when no server runs. Each call is logged with the idle timeout it sees.
FAKE_SCCACHE = """#!/bin/sh
echo "sccache $* idle=${SCCACHE_IDLE_TIMEOUT:-unset}" >> "$SCCACHE_LOG"
case "$1" in
  --start-server)
    if [ -n "$UNREACHABLE" ]; then echo 'cache storage failed to read' >&2; exit 2; fi ;;
  --stop-server) exit 2 ;;
esac
exit 0
"""


class LibEnvTest(unittest.TestCase):
    # A developer's own cache, flags and credentials don't reach the tests.
    def test_the_developers_environment_is_left_out(self):
        mine = {k: "mine" for k in ("SCCACHE_BUCKET", "LB_NINJA_FLAGS", "LB_IMDS_URL",
                                    "AWS_ACCESS_KEY_ID", "AWS_SECRET_ACCESS_KEY",
                                    "AWS_SESSION_TOKEN", "SCCACHE_IDLE_TIMEOUT")}
        with mock.patch.dict(os.environ, mine):
            out = bash('for k in ' + " ".join(mine) + '; do printf "%s|" "${!k:-}"; done').stdout
        self.assertEqual(out, "|" * len(mine))


def write(path, text, executable=False):
    os.makedirs(os.path.dirname(path), exist_ok=True)
    with open(path, "w") as f:
        f.write(textwrap.dedent(text))
    if executable:
        os.chmod(path, os.stat(path).st_mode | stat.S_IXUSR)
    return path


class SeriesForTest(unittest.TestCase):
    def series_for(self, path, platform):
        return bash(f"series_for {shlex.quote(path)} {platform}").stdout.split()

    def test_tags(self):
        tmp = tempfile.mkdtemp()
        path = write(os.path.join(tmp, "series"), """\
            # a comment
            lb/a.patch   # every platform
              lb/b.patch # [mac] indented, macOS only

            lb/c.patch
            lb/d.patch   #[linux] no space before the tag
            lb/e.patch   # mentions [mac] later, so for every platform
            """)
        self.assertEqual(self.series_for(path, "mac"),
                         ["lb/a.patch", "lb/b.patch", "lb/c.patch", "lb/e.patch"])
        self.assertEqual(self.series_for(path, "linux"),
                         ["lb/a.patch", "lb/c.patch", "lb/d.patch", "lb/e.patch"])

    def test_desktop_tag(self):
        tmp = tempfile.mkdtemp()
        path = write(os.path.join(tmp, "series"), """\
            a.patch   # [desktop] every desktop platform
            b.patch   # [android]
            c.patch
            """)
        for platform in ("mac", "linux", "win"):
            self.assertEqual(self.series_for(path, platform), ["a.patch", "c.patch"])
        self.assertEqual(self.series_for(path, "android"), ["b.patch", "c.patch"])

    def test_unreadable_series_is_an_error(self):
        result = bash("series_for /nonexistent/series mac", check=False)
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("can't read the patch series /nonexistent/series", result.stderr)

    def test_series_paths_keep_the_directory_as_it_is(self):
        for name in ("plain", "with space", "R&D", "a|b", "it's"):
            with self.subTest(name=name):
                folder = os.path.join(tempfile.mkdtemp(), name)
                write(os.path.join(folder, "series"), "lb/a.patch\nb.patch  # [linux]\n")
                out = bash(f"series_paths {shlex.quote(folder)} mac").stdout
                self.assertEqual(out, f"{folder}/lb/a.patch\n")

    def test_series_paths_of_an_empty_series(self):
        folder = tempfile.mkdtemp()
        write(os.path.join(folder, "series"), "# nothing yet\n")
        self.assertEqual(bash(f"series_paths {shlex.quote(folder)} mac").stdout, "")

    def test_series_paths_unreadable_series_fails(self):
        result = bash("series_paths /nonexistent mac; echo after", check=False)
        self.assertNotEqual(result.returncode, 0)
        self.assertNotIn("after", result.stdout)

    def test_fetch_scripts_apply_the_shared_series_first(self):
        with open(os.path.join(REPO, "android", "scripts", "fetch.sh")) as f:
            android = f.read()
        self.assertIn('series() { series_paths "$SHARED_PATCHES" android && '
                      'series_paths "$PATCHES" android; }', android)
        with open(os.path.join(DESKTOP, "scripts", "fetch.sh")) as f:
            desktop = f.read()
        self.assertIn('apply_series "$CHROMIUM/patches"\napply_series "$DESKTOP/patches"\n',
                      desktop)
        # The platform repo's series with our carried copies (prepare_series).
        self.assertIn('apply_series "$PU/patches" "$CARRIED/patches"\n', desktop)

    def test_agrees_with_check_patches_on_our_series(self):
        # fetch.sh (lib.sh) and check_patches.py must pick the same patches.
        for series, platforms in ((os.path.join(REPO, "chromium", "patches", "series"),
                                   ("mac", "linux", "android")),
                                  (os.path.join(DESKTOP, "patches", "series"), ("mac", "linux")),
                                  (os.path.join(REPO, "android", "patches", "series"), ("android",))):
            for platform in platforms:
                with self.subTest(series=series, platform=platform):
                    expected = [n for n, _ in check_patches.read_series(series, platform)]
                    self.assertEqual(self.series_for(series, platform), expected)
                    self.assertTrue(expected)


class PrepareSeriesTest(unittest.TestCase):
    """prepare_series: a series copied with our carried copies in place of the repo's own, and
    only the entries to apply for the platform left in it."""

    def setUp(self):
        self.dir = tempfile.mkdtemp(prefix="lb-prepare-")
        self.addCleanup(shutil.rmtree, self.dir)
        self.repo = os.path.join(self.dir, "repo")
        write(os.path.join(self.repo, "series"),
              "a.patch\nmac/b.patch  # [mac] b\nlinux/c.patch  # [linux] c\nskipped.patch\n")
        for name in ("a.patch", "mac/b.patch", "linux/c.patch", "skipped.patch"):
            write(os.path.join(self.repo, name), f"repo's {name}\n")
        self.exclude = write(os.path.join(self.dir, "exclude.txt"), "# ours\nskipped.patch  # why\n")
        self.copy = os.path.join(self.dir, "copy")

    def prepare(self, carried="", platform="mac"):
        return bash(f"prepare_series {shlex.quote(self.repo)} {shlex.quote(carried)} "
                    f"{shlex.quote(self.copy)} {platform} {shlex.quote(self.exclude)}", check=False)

    def read(self, name):
        with open(os.path.join(self.copy, name)) as f:
            return f.read()

    def test_without_carried_copies_the_repos_series_for_the_platform(self):
        self.assertEqual(self.prepare().returncode, 0)
        self.assertEqual(self.read("series"), "a.patch\nmac/b.patch\n")
        self.assertEqual(self.read("mac/b.patch"), "repo's mac/b.patch\n")
        # The repo itself is left as it was.
        with open(os.path.join(self.repo, "series")) as f:
            self.assertIn("skipped.patch", f.read())

    def test_a_carried_copy_replaces_the_repos_patch(self):
        carried = os.path.join(self.dir, "carried")
        write(os.path.join(carried, "mac/b.patch"), "our b, rebased\n")
        self.assertEqual(self.prepare(carried).returncode, 0)
        self.assertEqual(self.read("mac/b.patch"), "our b, rebased\n")
        self.assertEqual(self.read("a.patch"), "repo's a.patch\n")
        self.assertEqual(self.read("series"), "a.patch\nmac/b.patch\n")
        with open(os.path.join(self.repo, "mac/b.patch")) as f:
            self.assertEqual(f.read(), "repo's mac/b.patch\n")

    def test_a_carried_series_drops_and_adds_patches(self):
        carried = os.path.join(self.dir, "carried")
        write(os.path.join(carried, "series"), "mac/b.patch  # [mac] b\nmac/new.patch  # [mac] new\n")
        write(os.path.join(carried, "mac/new.patch"), "new\n")
        self.assertEqual(self.prepare(carried).returncode, 0)
        self.assertEqual(self.read("series"), "mac/b.patch\nmac/new.patch\n")
        self.assertEqual(self.read("mac/new.patch"), "new\n")

    def test_a_carried_folder_that_isnt_there_is_none(self):
        self.assertEqual(self.prepare(os.path.join(self.dir, "nothing")).returncode, 0)
        self.assertEqual(self.read("series"), "a.patch\nmac/b.patch\n")

    def test_an_earlier_copy_is_replaced(self):
        write(os.path.join(self.copy, "leftover.patch"), "x\n")
        self.assertEqual(self.prepare().returncode, 0)
        self.assertFalse(os.path.exists(os.path.join(self.copy, "leftover.patch")))

    def test_another_platforms_series(self):
        self.assertEqual(self.prepare(platform="linux").returncode, 0)
        self.assertEqual(self.read("series"), "a.patch\nlinux/c.patch\n")

    def test_an_unreadable_series_stops(self):
        os.remove(os.path.join(self.repo, "series"))
        result = self.prepare()
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("can't read the patch series", result.stderr)

    def test_an_unreadable_exclude_list_stops(self):
        # Rather than applying the patches it would have left out.
        os.remove(self.exclude)
        result = self.prepare()
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("can't read the exclude list", result.stderr)

    def test_a_series_with_everything_excluded_is_empty(self):
        write(self.exclude, "a.patch\nmac/b.patch\nskipped.patch\n")
        self.assertEqual(self.prepare().returncode, 0)
        self.assertEqual(self.read("series"), "")

    def test_an_empty_exclude_list_leaves_out_nothing(self):
        write(self.exclude, "# none\n")
        self.assertEqual(self.prepare().returncode, 0)
        self.assertEqual(self.read("series"), "a.patch\nmac/b.patch\nskipped.patch\n")


class BrandingValueTest(unittest.TestCase):
    def test_reads_the_products_branding(self):
        self.assertEqual(bash("branding_value PRODUCT_FULLNAME").stdout, "Little Browser\n")
        self.assertEqual(bash("branding_value COMPANY_FULLNAME").stdout,
                         "The Little Browser Team\n")

    def test_an_unknown_key_is_empty(self):
        self.assertEqual(bash("branding_value NO_SUCH_KEY").stdout, "")


@unittest.skipUnless(shutil.which("jq"), "needs jq")
class ListsBuildTest(unittest.TestCase):
    RELEASES = {"releases": [
        {"version": "2", "files": [{"platform": "macos", "arch": "arm64"}, {"platform": "android", "arch": "x64"}]},
        {"version": "1", "files": [{"platform": "android", "arch": "arm64"}]}]}

    def lists(self, releases, *build):
        with tempfile.TemporaryDirectory() as tmp:
            path = os.path.join(tmp, "releases.json")
            with open(path, "w") as f:
                json.dump(releases, f)
            result = bash(f"lists_build {shlex.quote(path)} {' '.join(build)}", check=False)
        self.assertEqual(result.stdout + result.stderr, "")
        return result.returncode == 0

    def test_a_published_build(self):
        for build in (("2", "macos", "arm64"), ("2", "android", "x64"), ("1", "android", "arm64")):
            self.assertTrue(self.lists(self.RELEASES, *build), build)

    # Another version's, another platform's, another CPU's, or two halves of different files.
    def test_a_build_that_isnt_published(self):
        for build in (("2", "android", "arm64"), ("2", "macos", "x64"), ("1", "android", "x64"),
                      ("1", "macos", "arm64"), ("3", "android", "arm64")):
            self.assertFalse(self.lists(self.RELEASES, *build), build)
        self.assertFalse(self.lists({"releases": []}, "1", "android", "arm64"))


class VersionPinsTest(unittest.TestCase):
    def pins(self, text):
        path = write(os.path.join(tempfile.mkdtemp(), "VERSIONS"), text)
        return bash(f"version_pins {shlex.quote(path)}").stdout

    def test_comments_and_order_dont_count(self):
        self.assertEqual(self.pins("# old header\nA=1\nB_TAG=2-1\n"),
                         self.pins("# a new header\n# over two lines\nB_TAG=2-1\nA=1\n"))

    def test_a_changed_pin_counts(self):
        self.assertNotEqual(self.pins("A=1\nB_TAG=2-1\n"), self.pins("A=1\nB_TAG=2-2\n"))

    # VERSIONS is sourced: what counts is the value bash reads.
    def test_inline_comments_quoting_and_spacing_dont_count(self):
        self.assertEqual(self.pins("A=1\nB_TAG=2-1\n"),
                         self.pins("A='1'  # one\nB_TAG=\"2-1\"   \n"))
        self.assertEqual(self.pins("A=1  # one\n"), "A=1\n")

    def test_a_pipe_is_read_once(self):
        out = bash("version_pins <(printf 'A=1\\nB=2\\n')").stdout
        self.assertEqual(out, "A=1\nB=2\n")

    def test_our_versions_have_pins(self):
        pins = self.pins(open(os.path.join(REPO, "chromium", "VERSIONS")).read())
        self.assertIn("CHROMIUM_VERSION=", pins)


class TreeLinksTest(unittest.TestCase):
    def setUp(self):
        self.repo = tempfile.mkdtemp()
        for d in ("chromium/lb", "core/lb-core", "old/lb", "src"):
            os.makedirs(os.path.join(self.repo, d))

    def check(self, lb_target):
        src = os.path.join(self.repo, "src")
        os.symlink(os.path.join(self.repo, lb_target), os.path.join(src, "lb"))
        os.symlink(os.path.join(self.repo, "core/lb-core"), os.path.join(src, "lb_core"))
        return bash(f"check_tree_links {shlex.quote(src)} {shlex.quote(self.repo)}", check=False)

    def test_current_links(self):
        self.assertEqual(self.check("chromium/lb").returncode, 0)

    def test_link_to_the_old_place(self):
        result = self.check("old/lb")
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("Delete", result.stderr)

    def test_dangling_link(self):
        result = self.check("desktop/lb")
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("doesn't link to", result.stderr)

    def test_android_build_stops_on_a_tree_for_another_checkout(self):
        # build.sh checks the links before building, as the desktop's does.
        for rel in ("android/scripts/build.sh", "chromium/scripts/lib.sh", "chromium/VERSIONS"):
            os.makedirs(os.path.dirname(os.path.join(self.repo, rel)), exist_ok=True)
            shutil.copy2(os.path.join(REPO, rel), os.path.join(self.repo, rel))
        os.makedirs(os.path.join(self.repo, "android/build/src"))
        result = subprocess.run(["bash", os.path.join(self.repo, "android/scripts/build.sh")],
                                capture_output=True, text=True)
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("doesn't link to", result.stderr)
        self.assertIn("fetch it again", result.stderr)

    def test_our_tree(self):
        src = os.path.join(DESKTOP, "build", "src")
        if not os.path.isdir(src):
            self.skipTest("no desktop tree")
        bash(f"check_tree_links {shlex.quote(src)} {shlex.quote(REPO)}")


class GnArgsTest(unittest.TestCase):
    def test_arch_from_machine(self):
        # What uname -m and lipo say, in our names; our own names aren't machine names.
        out = bash("for a in arm64 aarch64 x86_64; do arch_from_machine $a; done").stdout.split()
        self.assertEqual(out, ["arm64", "arm64", "x64"])
        for name in ("x64", "riscv64"):
            result = bash(f"arch_from_machine {name}", check=False)
            self.assertNotEqual(result.returncode, 0)
            self.assertIn(f"unknown machine architecture {name}", result.stderr)

    def test_merge_later_files_win(self):
        tmp = tempfile.mkdtemp()
        a = write(os.path.join(tmp, "a.gn"), """\
            # comment = ignored
            is_debug = true
            target_os = "android"   # trailing comment
            """)
        b = write(os.path.join(tmp, "b.gn"), "is_debug = false\nsymbol_level = 0\n")
        out = bash(f"merge_gn_args {a} {b}").stdout.splitlines()
        self.assertEqual(out, ["is_debug = false", 'target_os = "android"', "symbol_level = 0"])

    def test_write_gn_args(self):
        tmp = tempfile.mkdtemp()
        a = write(os.path.join(tmp, "a.gn"), "is_debug = false\n")
        out_dir = os.path.join(tmp, "out", "x")
        bash(f"write_gn_args {out_dir} arm64 {a}")
        with open(os.path.join(out_dir, "args.gn")) as f:
            self.assertEqual(f.read(), 'is_debug = false\ntarget_cpu = "arm64"\n')

    def test_write_gn_args_for_a_release(self):
        tmp = tempfile.mkdtemp()
        a = write(os.path.join(tmp, "a.gn"), "is_debug = false\n")
        out_dir = os.path.join(tmp, "out")
        bash(f"write_gn_args {out_dir} arm64 {a}",
             env={"LB_RELEASE": "157.0.8103.78-3", "CHROMIUM_VERSION": "157.0.8103.78"})
        with open(os.path.join(out_dir, "args.gn")) as f:
            self.assertEqual(f.read(), 'is_debug = false\ntarget_cpu = "arm64"\n'
                                       "lb_release_revision = 3\n")

    # An empty LB_RELEASE (CI without a tag) is no release: the build keeps GN's default, 0.
    def test_write_gn_args_with_an_empty_release(self):
        tmp = tempfile.mkdtemp()
        a = write(os.path.join(tmp, "a.gn"), "is_debug = false\n")
        out_dir = os.path.join(tmp, "out")
        bash(f"write_gn_args {out_dir} arm64 {a}", env={"LB_RELEASE": ""})
        with open(os.path.join(out_dir, "args.gn")) as f:
            self.assertNotIn("lb_release_revision", f.read())

    def test_write_gn_args_for_a_release_of_another_version(self):
        tmp = tempfile.mkdtemp()
        a = write(os.path.join(tmp, "a.gn"), "is_debug = false\n")
        result = bash(f"write_gn_args {tmp}/out arm64 {a}", check=False,
                      env={"LB_RELEASE": "156.0.1.2-1", "CHROMIUM_VERSION": "157.0.8103.78"})
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("not on this tree's Chromium version, 157.0.8103.78", result.stderr)
        self.assertFalse(os.path.exists(os.path.join(tmp, "out", "args.gn")))

    # A caller that tests write_gn_args (errexit off there) still sees it fail, with no args.gn.
    def test_write_gn_args_for_a_wrong_release_fails_in_a_condition_too(self):
        tmp = tempfile.mkdtemp()
        a = write(os.path.join(tmp, "a.gn"), "is_debug = false\n")
        result = bash(f"if write_gn_args {tmp}/out arm64 {a}; then echo wrote; else echo failed; fi",
                      env={"LB_RELEASE": "157.0.8103.79-3", "CHROMIUM_VERSION": "157.0.8103.78"})
        self.assertEqual(result.stdout, "failed\n")
        self.assertIn("not on this tree's Chromium version", result.stderr)
        self.assertFalse(os.path.exists(os.path.join(tmp, "out", "args.gn")))

    def test_write_gn_args_for_a_release_needs_the_chromium_version(self):
        tmp = tempfile.mkdtemp()
        a = write(os.path.join(tmp, "a.gn"), "is_debug = false\n")
        result = bash(f"unset CHROMIUM_VERSION; write_gn_args {tmp}/out arm64 {a}", check=False,
                      env={"LB_RELEASE": "157.0.8103.78-3"})
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("source chromium/VERSIONS first", result.stderr)

    def test_write_gn_args_with_a_compiler_cache(self):
        tmp = tempfile.mkdtemp()
        a = write(os.path.join(tmp, "a.gn"), "is_debug = false\n")
        write(os.path.join(tmp, "bin", "sccache"), FAKE_SCCACHE, executable=True)
        log = os.path.join(tmp, "calls")
        out_dir = os.path.join(tmp, "out")
        path = f"{tmp}/bin:{os.environ['PATH']}"
        bash(f"write_gn_args {out_dir} x64 {a}",
             env={"LB_CC_WRAPPER": "sccache", "PATH": path, "SCCACHE_LOG": log})
        with open(os.path.join(out_dir, "args.gn")) as f:
            self.assertEqual(f.read().splitlines()[-2:],
                             ['cc_wrapper = "sccache"', "use_clang_modules = false"])
        # A server already running is replaced by one that lives for the whole build.
        with open(log) as f:
            self.assertEqual(f.read().splitlines(), ["sccache --stop-server idle=0",
                                                     "sccache --start-server idle=0"])

    # Only sccache needs Clang modules off; another wrapper leaves the tree's default.
    def test_write_gn_args_with_another_compiler_wrapper(self):
        tmp = tempfile.mkdtemp()
        a = write(os.path.join(tmp, "a.gn"), "is_debug = false\n")
        write(os.path.join(tmp, "bin", "ccache"), "#!/bin/sh\n", executable=True)
        out_dir = os.path.join(tmp, "out")
        path = f"{tmp}/bin:{os.environ['PATH']}"
        bash(f"write_gn_args {out_dir} x64 {a}", env={"LB_CC_WRAPPER": "ccache", "PATH": path})
        with open(os.path.join(out_dir, "args.gn")) as f:
            lines = f.read().splitlines()
        self.assertEqual(lines[-1], 'cc_wrapper = "ccache"')
        self.assertNotIn("use_clang_modules = false", lines)

    # An sccache whose cache can't be reached fails every compile: the build goes without it.
    def test_write_gn_args_without_a_cache_that_cannot_start(self):
        tmp = tempfile.mkdtemp()
        a = write(os.path.join(tmp, "a.gn"), "is_debug = false\n")
        write(os.path.join(tmp, "bin", "sccache"), FAKE_SCCACHE, executable=True)
        out_dir = os.path.join(tmp, "out")
        path = f"{tmp}/bin:{os.environ['PATH']}"
        result = bash(f"write_gn_args {out_dir} x64 {a}",
                      env={"LB_CC_WRAPPER": "sccache", "PATH": path, "UNREACHABLE": "1",
                           "SCCACHE_LOG": os.path.join(tmp, "calls")})
        with open(os.path.join(out_dir, "args.gn")) as f:
            self.assertEqual(f.read(), 'is_debug = false\ntarget_cpu = "x64"\n')
        self.assertIn("cache storage failed to read", result.stderr)
        self.assertIn("building without the compiler cache", result.stderr)

    def test_write_gn_args_missing_compiler_cache(self):
        tmp = tempfile.mkdtemp()
        a = write(os.path.join(tmp, "a.gn"), "is_debug = false\n")
        result = bash(f"write_gn_args {tmp}/out x64 {a}",
                      env={"LB_CC_WRAPPER": "no-such-cache"}, check=False)
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("LB_CC_WRAPPER=no-such-cache not found", result.stderr)

    def test_write_gn_args_keeps_another_architectures_build(self):
        tmp = tempfile.mkdtemp()
        a = write(os.path.join(tmp, "a.gn"), "is_debug = false\n")
        out_dir = os.path.join(tmp, "out")
        bash(f"write_gn_args {out_dir} arm64 {a}")
        bash(f"write_gn_args {out_dir} arm64 {a}")   # the same architecture again is fine
        result = bash(f"write_gn_args {out_dir} x64 {a}", check=False)
        self.assertNotEqual(result.returncode, 0)
        self.assertIn('holds an arm64 build, not x64: move or delete it', result.stderr)
        with open(os.path.join(out_dir, "args.gn")) as f:
            self.assertEqual(f.read().splitlines()[-1], 'target_cpu = "arm64"')

    def test_write_gn_args_sets_the_architecture_once(self):
        # The architecture is build.sh's alone: an arg file's own target_cpu doesn't reach args.gn.
        tmp = tempfile.mkdtemp()
        a = write(os.path.join(tmp, "a.gn"), 'target_cpu = "arm64"\nis_debug = false\n')
        out_dir = os.path.join(tmp, "out")
        bash(f"write_gn_args {out_dir} x64 {a}")
        with open(os.path.join(out_dir, "args.gn")) as f:
            self.assertEqual(f.read(), 'is_debug = false\ntarget_cpu = "x64"\n')

    def test_our_arg_files_leave_the_architecture_to_build_sh(self):
        args = os.path.join(DESKTOP, "args")
        for name in sorted(os.listdir(args)):
            with open(os.path.join(args, name)) as f:
                lines = [l.split("#", 1)[0].strip() for l in f]
            with self.subTest(file=name):
                self.assertFalse([l for l in lines if l.startswith("target_cpu")])

    def test_host_arch(self):
        tmp = tempfile.mkdtemp()
        def host(machine, translated):
            write(os.path.join(tmp, "bin", "uname"), f"#!/bin/sh\necho {machine}\n", executable=True)
            write(os.path.join(tmp, "bin", "sysctl"),
                  "#!/bin/sh\n" + (f"echo {translated}\n" if translated is not None else "exit 1\n"),
                  executable=True)
            return bash("host_arch", env={"PATH": f"{tmp}/bin:{os.environ['PATH']}"}, check=False)
        self.assertEqual(host("arm64", "0").stdout.strip(), "arm64")
        self.assertEqual(host("x86_64", "0").stdout.strip(), "x64")
        self.assertEqual(host("x86_64", None).stdout.strip(), "x64")   # an Intel Mac, or Linux
        rosetta = host("x86_64", "1")
        self.assertNotEqual(rosetta.returncode, 0)
        self.assertIn("Rosetta", rosetta.stderr)

    def test_out_dir_per_architecture(self):
        out = bash("out_dir Default arm64 arm64; out_dir Default x64 arm64; "
                   "out_dir Dev x64 x64; out_dir Dev arm64 x64").stdout.split()
        self.assertEqual(out, ["out/Default", "out/Default-x64", "out/Dev", "out/Dev-arm64"])
        for args in ("riscv64 arm64", "x86_64 arm64", "aarch64 arm64", "arm64 x86_64"):
            result = bash(f"out_dir Default {args}", check=False)
            self.assertNotEqual(result.returncode, 0, args)
            self.assertIn("is arm64 or x64", result.stderr)


class ReleaseRevisionTest(unittest.TestCase):
    def revision(self, release, chromium="157.0.8103.78"):
        return bash(f"release_revision {shlex.quote(release)} {chromium}", check=False)

    def test_revisions(self):
        for release, revision in (("157.0.8103.78-1", "1"), ("157.0.8103.78-3", "3"),
                                  ("157.0.8103.78-9", "9"), ("157.0.8103.78-10", "10")):
            result = self.revision(release)
            self.assertEqual(result.returncode, 0, result.stderr)
            self.assertEqual(result.stdout, revision + "\n")

    def test_not_a_release_version(self):
        for release in ("157.0.8103.78", "157.0.8103.78-", "157.0.8103.78-0",
                        "157.0.8103.78-01", "v157.0.8103.78-1", "157.0.8103-1",
                        "157.0.8103.78-1a", "157.0.8103.78-1 ", "157.0.8103.78-11",
                        "157.0.8103.78-12", "157.0.8103.78-100", "157.0.8103.78-010",
                        "157.0.8103.78-4294967299"):
            result = self.revision(release)
            self.assertNotEqual(result.returncode, 0, release)
            self.assertIn("is not <Chromium version>-<revision>, such as 157.0.8103.78-1",
                          result.stderr)

    def test_another_chromium_version(self):
        result = self.revision("157.0.8103.79-1")
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("release 157.0.8103.79-1 is not on this tree's Chromium version, "
                      "157.0.8103.78", result.stderr)



class CiReleaseTagTest(unittest.TestCase):
    """The release jobs in .gitlab-ci.yml run on the tags release_revision accepts, and their
    builds get the tag's version, so About shows it."""

    TAGS = ("v157.0.8103.78-1", "v157.0.8103.78-9", "v157.0.8103.78-10", "v157.0.8103.78-11",
            "v157.0.8103.78-12", "v157.0.8103.78-0", "v157.0.8103.78-01", "v157.0.8103.78-100", "v157.0.8103.78-1-rc1",
            "v157.0.8103-1", "157.0.8103.78-1", "android-test", "")

    @classmethod
    def setUpClass(cls):
        with open(os.path.join(REPO, ".gitlab-ci.yml")) as f:
            cls.ci = f.read()

    @staticmethod
    def accepted(tag):
        """Whether release_revision accepts <tag> without its v, as a release on its own
        Chromium version."""
        release = tag[1:] if tag.startswith("v") else "-"
        chromium = release.split("-", 1)[0]
        return bash(f"release_revision {shlex.quote(release)} {shlex.quote(chromium)}",
                    check=False).returncode == 0 and tag.startswith("v")

    # The sync store's releases (server/sync-store) have tags of their own, sync-store-v<x.y.z>.
    STORE_TAGS = ("sync-store-v1.0.0", "sync-store-v12.3.45")

    def rules(self):
        """The browser's release tag rules and the sync store's: every rule but the release-tag
        check's, which runs on every v* tag."""
        rules = set(re.findall(r"\$CI_COMMIT_TAG =~ /(.*)/$", self.ci, re.M)) - {"^v"}
        store = {r for r in rules if r.startswith("^sync-store-v")}
        return rules - store, store

    def test_release_rules_take_the_releases_form(self):
        browser, _ = self.rules()
        self.assertEqual(len(browser), 1, browser)  # one form for every release job
        rule = re.compile(browser.pop())  # GitLab's RE2 syntax here is also Python's
        for tag in self.TAGS + self.STORE_TAGS:
            self.assertEqual(bool(rule.search(tag)), self.accepted(tag), tag)

    # A store release builds no browser, and a browser release deploys no store.
    def test_store_release_rules_take_only_store_tags(self):
        _, store = self.rules()
        self.assertEqual(len(store), 1, store)
        rule = re.compile(store.pop())
        for tag in self.STORE_TAGS:
            self.assertTrue(rule.search(tag), tag)
        for tag in self.TAGS + ("sync-store-v1.0", "sync-store-1.0.0", "sync-store-v1.0.0-rc1"):
            self.assertFalse(rule.search(tag), tag)

    # Each form belongs to its own jobs: the store's only to the sync-store ones.
    def test_each_tag_form_is_in_its_own_jobs(self):
        jobs = re.split(r"(?m)^(?=[.\w][\w.-]*:)", self.ci)
        tagged = {}
        for job in jobs:
            name = job.split(":", 1)[0]
            for rule in re.findall(r"\$CI_COMMIT_TAG =~ /(.*)/$", job, re.M):
                tagged.setdefault(name, set()).add(rule.startswith("^sync-store-v"))
        self.assertTrue(tagged)
        for name, forms in tagged.items():
            self.assertEqual(forms, {name.startswith("sync-store")}, name)

    # A v* tag the release jobs don't run on fails the release-tag check instead.
    def test_the_release_tag_check(self):
        job = re.search(r"(?ms)^release-tag:\n(.*?)\n\n", self.ci)
        self.assertIsNotNone(job)
        self.assertIn("    - if: $CI_COMMIT_TAG =~ /^v/\n", job.group(1))
        script = re.search(r"(?m)^    - (bash -c .*release_revision.*)$", job.group(1)).group(1)
        for tag in self.TAGS:
            if not tag.startswith("v"):
                continue
            repo = tempfile.mkdtemp()
            self.addCleanup(shutil.rmtree, repo)
            os.makedirs(os.path.join(repo, "chromium", "scripts"))
            shutil.copy(os.path.join(REPO, "chromium", "scripts", "lib.sh"),
                        os.path.join(repo, "chromium", "scripts"))
            # The tree is on the tag's Chromium version, as a tag's own commit is.
            write(os.path.join(repo, "chromium", "VERSIONS"),
                  f"CHROMIUM_VERSION={tag[1:].split('-', 1)[0]}\n")
            result = subprocess.run(["bash", "-c", script], cwd=repo, capture_output=True,
                                    text=True, env=dict(os.environ, CI_COMMIT_TAG=tag))
            self.assertEqual(result.returncode == 0, self.accepted(tag), (tag, result.stderr))

    def test_the_macos_build_gets_the_tag(self):
        # One template builds every architecture (LB_ARCH), so each gets the tag.
        self.assertRegex(self.ci, r'(?m)^    - LB_RELEASE="\$\{CI_COMMIT_TAG#v\}" '
                                  r'desktop/scripts/build\.sh "\$LB_ARCH"')

    # The Android job runs on any pipeline: only a release tag gives its build a version.
    def test_the_android_build_gets_a_release_tag_only(self):
        line = re.search(r'(?m)^    - (if \[\[ "\$\{CI_COMMIT_TAG:-\}" .*export LB_RELEASE=.*)$',
                         self.ci)
        self.assertIsNotNone(line)
        self.assertRegex(self.ci, r'(?m)^    - android/scripts/build\.sh "\$LB_ANDROID_CPU"'
                                  r' \|\| build_status=\$\?$')
        for tag in self.TAGS:
            out = bash(f'{line.group(1)}\necho "${{LB_RELEASE:-}}"',
                       env={"CI_COMMIT_TAG": tag}).stdout
            self.assertEqual(out, (tag[1:] if self.accepted(tag) else "") + "\n", tag)


class ReleaseTreeTest(unittest.TestCase):
    def tree(self, version):
        src = tempfile.mkdtemp()
        major, minor, build, patch = version.split(".")
        write(os.path.join(src, "chrome", "VERSION"),
              f"MAJOR={major}\nMINOR={minor}\nBUILD={build}\nPATCH={patch}\n")
        return src

    def test_a_release_on_the_trees_version(self):
        src = self.tree("157.0.8103.78")
        bash(f"check_release_tree {src}",
             env={"LB_RELEASE": "157.0.8103.78-3", "CHROMIUM_VERSION": "157.0.8103.78"})

    # A tree fetched before a VERSIONS bump would show the old version with the new revision.
    def test_a_release_on_an_older_tree(self):
        src = self.tree("156.0.7000.1")
        result = bash(f"check_release_tree {src}", check=False,
                      env={"LB_RELEASE": "157.0.8103.78-1", "CHROMIUM_VERSION": "157.0.8103.78"})
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("is Chromium 156.0.7000.1, not 157.0.8103.78 (chromium/VERSIONS)",
                      result.stderr)

    def test_a_release_without_a_tree(self):
        result = bash("check_release_tree /nonexistent", check=False,
                      env={"LB_RELEASE": "157.0.8103.78-1", "CHROMIUM_VERSION": "157.0.8103.78"})
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("can't read /nonexistent/chrome/VERSION", result.stderr)

    def test_no_release_checks_nothing(self):
        bash("check_release_tree /nonexistent", env={"CHROMIUM_VERSION": "157.0.8103.78"})

    def test_the_build_scripts_check_it(self):
        for script in ("desktop/scripts/build.sh", "android/scripts/build.sh"):
            with open(os.path.join(REPO, script)) as f:
                self.assertIn('\ncheck_release_tree "$SRC"\n', f.read(), script)


FAKE_IMDS_CURL = """#!/bin/sh
# Answers as the instance metadata service would; fails when NO_IMDS is set.
[ -n "$NO_IMDS" ] && exit 7
for arg in "$@"; do
  case "$arg" in
    */latest/api/token) echo TOKEN; exit 0 ;;
    */security-credentials/) echo build-role; exit 0 ;;
    */security-credentials/build-role)
      echo '{"AccessKeyId": "AKIA1", "SecretAccessKey": "s3cret", "Token": "tok"}'; exit 0 ;;
  esac
done
exit 22
"""


class InstanceCredentialsTest(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.mkdtemp()
        write(os.path.join(self.tmp, "bin", "curl"), FAKE_IMDS_CURL, executable=True)
        self.env = {"PATH": f"{self.tmp}/bin:{os.environ['PATH']}", "AWS_ACCESS_KEY_ID": ""}

    def run_it(self, env=None):
        return bash('export_instance_credentials; '
                    'echo "${AWS_ACCESS_KEY_ID:-}|${AWS_SECRET_ACCESS_KEY:-}|${AWS_SESSION_TOKEN:-}"',
                    env={**self.env, **(env or {})})

    # The role's credentials are exported, and nothing about them is printed.
    def test_exports_the_roles_credentials_silently(self):
        result = self.run_it()
        self.assertEqual(result.stdout.strip(), "AKIA1|s3cret|tok")
        self.assertEqual(result.stderr, "")

    def test_credentials_already_set_stay(self):
        result = self.run_it({"AWS_ACCESS_KEY_ID": "MINE", "AWS_SECRET_ACCESS_KEY": "x"})
        self.assertEqual(result.stdout.strip(), "MINE|x|")

    # No metadata service (a developer's machine): nothing is exported, and nothing fails.
    def test_without_a_metadata_service_nothing_changes(self):
        result = self.run_it({"NO_IMDS": "1"})
        self.assertEqual(result.stdout.strip(), "||")

    # write_gn_args fetches them before starting an S3-backed sccache, which then has them.
    def test_an_s3_sccache_starts_with_the_credentials(self):
        seen = os.path.join(self.tmp, "seen")
        write(os.path.join(self.tmp, "bin", "sccache"),
              f'#!/bin/sh\necho "$AWS_ACCESS_KEY_ID" > {shlex.quote(seen)}\n', executable=True)
        a = write(os.path.join(self.tmp, "a.gn"), "is_debug = false\n")
        bash(f"write_gn_args {self.tmp}/out x64 {a}",
             env={**self.env, "LB_CC_WRAPPER": "sccache", "SCCACHE_BUCKET": "cache"})
        with open(seen) as f:
            self.assertEqual(f.read().strip(), "AKIA1")
        # A local cache (no bucket) needs none.
        os.remove(seen)
        bash(f"write_gn_args {self.tmp}/out2 x64 {a}",
             env={**self.env, "LB_CC_WRAPPER": "sccache"})
        with open(seen) as f:
            self.assertEqual(f.read().strip(), "")


# Stands in for `aws secretsmanager get-secret-value`: logs its arguments, and answers as
# Secrets Manager does for $ANSWER: a value (with a warning on stderr, which must stay out of it),
# no value yet, or no permission.
FAKE_AWS_SECRETS = """#!/bin/sh
echo "$*" >> "$AWS_LOG"
case "$ANSWER" in
  value) echo "a warning the CLI printed" >&2; printf 'line one\\nline two\\n' ;;
  empty) echo "An error occurred (ResourceNotFoundException) when calling the GetSecretValue" \\
              "operation: Secrets Manager can't find the specified secret value for staging" \\
              "label: AWSCURRENT" >&2; exit 254 ;;
  *) echo "An error occurred (AccessDeniedException) when calling the GetSecretValue" \\
          "operation: not authorized" >&2; exit 254 ;;
esac
"""


class AwsSecretTest(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.mkdtemp()
        self.addCleanup(shutil.rmtree, self.tmp)
        write(os.path.join(self.tmp, "bin", "aws"), FAKE_AWS_SECRETS, executable=True)
        self.log = os.path.join(self.tmp, "log")

    def run_it(self, answer, check=True):
        return bash('v="$(aws_secret eu-west-1 some/secret)"; printf "[%s]" "$v"',
                    env={"PATH": f"{self.tmp}/bin:{os.environ['PATH']}", "AWS_LOG": self.log,
                         "ANSWER": answer}, check=check)

    def test_the_value_without_the_clis_stderr(self):
        result = self.run_it("value")
        self.assertEqual(result.stdout, "[line one\nline two]")
        with open(self.log) as f:
            self.assertEqual(f.read().split(), [
                "--region", "eu-west-1", "secretsmanager", "get-secret-value", "--secret-id",
                "some/secret", "--query", "SecretString", "--output", "text"])

    def test_no_value_yet_is_nothing(self):
        result = self.run_it("empty")
        self.assertEqual(result.stdout, "[]")

    # Any other failure stops the caller with the CLI's message.
    def test_other_failures_stop_the_run(self):
        result = self.run_it("denied", check=False)
        self.assertNotEqual(result.returncode, 0)
        self.assertEqual(result.stdout, "")
        self.assertIn("can't read some/secret: An error occurred (AccessDeniedException)",
                      result.stderr)

    def test_without_the_aws_cli_stops(self):
        # A PATH with bash on it and no aws.
        only_bash = os.path.join(self.tmp, "only-bash")
        os.makedirs(only_bash)
        os.symlink(shutil.which("bash"), os.path.join(only_bash, "bash"))
        result = bash('v="$(aws_secret eu-west-1 some/secret)"', check=False,
                      env={"PATH": only_bash})
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("needs the aws CLI on PATH", result.stderr)


class CheckPythonTest(unittest.TestCase):
    """check_python: the python3 first on PATH is new enough for Chromium's build scripts."""

    def check(self, script):
        # A python3 stand-in first on PATH, running <script> whatever it is asked.
        tmp = tempfile.mkdtemp(prefix="lb-python-")
        write(os.path.join(tmp, "python3"), f"#!/bin/sh\n{script}\n", executable=True)
        return bash("check_python; echo passed", env={"PATH": f"{tmp}:{os.environ['PATH']}"},
                    check=False)

    def test_3_10_and_newer_pass(self):
        for version in ("3.10", "3.12", "3.14", "4.0"):
            with self.subTest(version=version):
                result = self.check(f"echo {version}")
                self.assertEqual(result.returncode, 0, result.stderr)
                self.assertIn("passed", result.stdout)

    def test_macos_own_3_9_stops_it_naming_the_python(self):
        # /usr/bin/python3 on macOS: Chromium's scripts fail on its `X | Y` type unions.
        for version in ("3.9", "3.6", "2.7"):
            with self.subTest(version=version):
                result = self.check(f"echo {version}")
                self.assertNotEqual(result.returncode, 0)
                self.assertNotIn("passed", result.stdout)
                self.assertIn(f"is {version}; the build needs 3.10 or newer", result.stderr)
                self.assertIn("lb-python-", result.stderr)

    def test_a_python3_that_does_not_run_stops_it(self):
        result = self.check("exit 1")
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("no working python3 on PATH", result.stderr)

    def test_the_real_python3_passes(self):
        # The one running these tests, which CI and the build hosts share.
        self.assertEqual(bash("check_python").returncode, 0)

    def test_the_build_scripts_check_it(self):
        # Before any download or build step, so a bad python3 stops them at once.
        for script in ("desktop/scripts/fetch.sh", "desktop/scripts/build.sh",
                       "android/scripts/fetch.sh", "android/scripts/build.sh"):
            with self.subTest(script=script):
                with open(os.path.join(REPO, script)) as f:
                    self.assertRegex(f.read(), r"(?m)^(\[ \"\$PATCHES_ONLY\" = 1 \] \|\| )?check_python$")


class RunNinjaTest(unittest.TestCase):
    STEPS = "printf '[1/1000] a\\n[2/1000] b\\n[500/1000] c\\nwarning: w\\n[1000/1000] d\\n'"

    def test_ci_keeps_every_500th_step_and_the_rest(self):
        out = bash(f"run_ninja sh -c {shlex.quote(self.STEPS)}", env={"CI": "true"}).stdout
        self.assertEqual(out.splitlines(), ["[500/1000] c", "warning: w", "[1000/1000] d"])

    def test_outside_ci_prints_everything(self):
        out = bash(f"run_ninja sh -c {shlex.quote(self.STEPS)}").stdout
        self.assertEqual(len(out.splitlines()), 5)

    def test_failure_fails_in_ci_too(self):
        for env in ({}, {"CI": "true"}):
            with self.subTest(env=env):
                result = bash("run_ninja false; echo reached", env=env, check=False)
                self.assertNotEqual(result.returncode, 0)
                self.assertNotIn("reached", result.stdout)


class AddGoogleApiKeyTest(unittest.TestCase):
    RELEASE = {"LB_RELEASE": "157.0.8103.78-3"}

    def setUp(self):
        self.out = tempfile.mkdtemp(prefix="lb-out-")
        write(os.path.join(self.out, "args.gn"),
              'google_api_key = ""\nis_official_build = true\ntarget_cpu = "arm64"\n')

    def args(self):
        with open(os.path.join(self.out, "args.gn")) as f:
            return f.read()

    def test_a_release_gets_the_key_in_place_of_the_empty_one(self):
        bash(f"add_google_api_key {self.out}",
             env={**self.RELEASE, "LB_GOOGLE_API_KEY": "AIzaTest_key-123"})
        self.assertEqual(self.args(), 'is_official_build = true\ntarget_cpu = "arm64"\n'
                                      'google_api_key = "AIzaTest_key-123"\n')

    def test_other_builds_stay_keyless(self):
        for env in ({"LB_GOOGLE_API_KEY": "AIzaTest"}, {"LB_RELEASE": "", "LB_GOOGLE_API_KEY": "AIzaTest"}):
            bash(f"add_google_api_key {self.out}", env=env)
            self.assertIn('google_api_key = ""\n', self.args())
            self.assertNotIn("AIzaTest", self.args())

    def test_a_release_without_the_key_fails(self):
        for key in ({}, {"LB_GOOGLE_API_KEY": ""}):
            result = bash(f"add_google_api_key {self.out}", env={**self.RELEASE, **key}, check=False)
            self.assertNotEqual(result.returncode, 0)
            self.assertIn("needs LB_GOOGLE_API_KEY", result.stderr)
            self.assertIn('google_api_key = ""\n', self.args())

    def test_the_check_passes_a_release_with_its_key_and_other_builds_without_one(self):
        for env in ({**self.RELEASE, "LB_GOOGLE_API_KEY": "AIzaTest_key-123"}, {},
                    {"LB_RELEASE": ""}):
            self.assertEqual(bash("check_google_api_key", env=env, check=False).returncode, 0)

    def test_the_check_stops_a_release_without_a_key_or_with_one_that_isnt(self):
        for key, error in (({}, "needs LB_GOOGLE_API_KEY"),
                           ({"LB_GOOGLE_API_KEY": ""}, "needs LB_GOOGLE_API_KEY"),
                           ({"LB_GOOGLE_API_KEY": "AIza key"}, "isn't an API key")):
            result = bash("check_google_api_key", env={**self.RELEASE, **key}, check=False)
            self.assertNotEqual(result.returncode, 0)
            self.assertIn(error, result.stderr)

    # A key is pasted into GN as a string: a quote or newline in it would change other args.
    def test_a_key_that_isnt_one_fails(self):
        for key in ('AIza"\nis_debug = true', "AIza key", "AIza$x"):
            result = bash(f"add_google_api_key {self.out}",
                          env={**self.RELEASE, "LB_GOOGLE_API_KEY": key}, check=False)
            self.assertNotEqual(result.returncode, 0)
            self.assertIn("isn't an API key", result.stderr)
            self.assertNotIn("is_debug", self.args())


class GnBuildTest(unittest.TestCase):
    def setUp(self):
        self.src = tempfile.mkdtemp(prefix="lb-src-")
        self.log = os.path.join(self.src, "calls")
        for tool in ("gn", "ninja"):
            write(os.path.join(self.src, "tools", tool),
                  f'#!/bin/sh\necho "{tool} $*" >> {shlex.quote(self.log)}\n', executable=True)
        write(os.path.join(self.src, "out", "A", "args.gn"), 'target_cpu = "arm64"\n')

    def calls(self):
        with open(self.log) as f:
            return f.read().splitlines()

    def test_gen_then_ninja(self):
        out = bash(f"gn_build {self.src} out/A tools/gn tools/ninja chrome lb_unittests").stdout
        self.assertIn('  target_cpu = "arm64"', out)
        self.assertEqual(self.calls(), ["gn gen out/A --fail-on-unused-args",
                                        "ninja -C out/A chrome lb_unittests"])

    # The log shows that a key is set, never the key itself.
    def test_the_key_is_not_printed(self):
        write(os.path.join(self.src, "out", "A", "args.gn"),
              'target_cpu = "arm64"\ngoogle_api_key = "AIzaSecret"\n')
        out = bash(f"gn_build {self.src} out/A tools/gn tools/ninja chrome").stdout
        self.assertNotIn("AIzaSecret", out)
        self.assertIn("  google_api_key = (set)", out)

    def test_ninja_flags(self):
        bash(f"gn_build {self.src} out/A tools/gn tools/ninja chrome",
             env={"LB_NINJA_FLAGS": "-k 0"})
        self.assertEqual(self.calls()[-1], "ninja -k 0 -C out/A chrome")

    # The cache's stats follow the build only when the args use it: a build that left an
    # unreachable sccache out (write_gn_args) doesn't fail at the end asking it for them.
    def test_sccache_stats_only_when_the_args_use_it(self):
        write(os.path.join(self.src, "bin", "sccache"), FAKE_SCCACHE, executable=True)
        env = {"LB_CC_WRAPPER": "sccache", "PATH": f"{self.src}/bin:{os.environ['PATH']}",
               "SCCACHE_LOG": self.log}
        bash(f"gn_build {self.src} out/A tools/gn tools/ninja chrome", env=env)
        self.assertFalse([c for c in self.calls() if c.startswith("sccache")])
        write(os.path.join(self.src, "out", "A", "args.gn"),
              'target_cpu = "arm64"\ncc_wrapper = "sccache"\n')
        bash(f"gn_build {self.src} out/A tools/gn tools/ninja chrome", env=env)
        # The stats, then the server write_gn_args started stops.
        self.assertEqual([c.split(" idle=")[0] for c in self.calls()[-2:]],
                         ["sccache --show-stats", "sccache --stop-server"])

    # A failed build still prints the stats and stops the server, and still fails.
    def test_sccache_stops_after_a_failed_build(self):
        write(os.path.join(self.src, "bin", "sccache"), FAKE_SCCACHE, executable=True)
        write(os.path.join(self.src, "tools", "ninja"),
              f'#!/bin/sh\necho "ninja $*" >> {shlex.quote(self.log)}\nexit 1\n', executable=True)
        write(os.path.join(self.src, "out", "A", "args.gn"),
              'target_cpu = "arm64"\ncc_wrapper = "sccache"\n')
        result = bash(f"gn_build {self.src} out/A tools/gn tools/ninja chrome; echo reached",
                      env={"PATH": f"{self.src}/bin:{os.environ['PATH']}", "SCCACHE_LOG": self.log},
                      check=False)
        self.assertNotEqual(result.returncode, 0)
        self.assertNotIn("reached", result.stdout)
        self.assertEqual([c.split(" idle=")[0] for c in self.calls()[-2:]],
                         ["sccache --show-stats", "sccache --stop-server"])

    def test_gen_failure_stops_the_build(self):
        write(os.path.join(self.src, "tools", "gn"), "#!/bin/sh\nexit 3\n", executable=True)
        result = bash(f"gn_build {self.src} out/A tools/gn tools/ninja chrome", check=False)
        self.assertNotEqual(result.returncode, 0)
        self.assertFalse(os.path.exists(self.log))


ENTRY = """\
    PLATFORM_LABEL="Test OS"
    PLATFORM_HOST="TestOS"
    PLATFORM_ARCHS="arm64 x64"
    PLATFORM_REPO="ungoogled-chromium-test"
    PLATFORM_REPO_URL="https://example.invalid/repo"
    PLATFORM_TAG="1-1"
    PLATFORM_FLAGS="flags.test.gn"
    PLATFORM_GN="gn"
    PLATFORM_NINJA="ninja"
    PLATFORM_TARGETS="chrome"
    platform_fetch_source() { :; }
    platform_toolchains() { :; }
    platform_branding() { :; }
    platform_prebuild() { :; }
    platform_report() { :; }
    platform_run() { :; }
    platform_package() { :; }
    """


class PlatformEntryTest(unittest.TestCase):
    def setUp(self):
        self.dir = tempfile.mkdtemp(prefix="lb-platforms-")

    def load(self, name, then="echo $PLATFORM"):
        return bash(f"load_platform {self.dir} {name}\n{then}", check=False)

    def test_complete_entry(self):
        write(os.path.join(self.dir, "test.sh"), ENTRY)
        result = self.load("test", 'echo "$PLATFORM $PLATFORM_LABEL"; check_arch arm64')
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(result.stdout.strip(), "test Test OS")

    def test_unknown_platform_lists_the_known_ones(self):
        write(os.path.join(self.dir, "test.sh"), ENTRY)
        write(os.path.join(self.dir, "other.sh"), ENTRY)
        result = self.load("beos")
        self.assertNotEqual(result.returncode, 0)
        self.assertIn('no desktop platform "beos" (have: other test)', result.stderr)

    def test_missing_variable(self):
        write(os.path.join(self.dir, "test.sh"), ENTRY.replace('PLATFORM_TAG="1-1"\n', ""))
        result = self.load("test")
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("test.sh doesn't set PLATFORM_TAG", result.stderr)

    def test_missing_hook(self):
        write(os.path.join(self.dir, "test.sh"),
              ENTRY.replace("platform_toolchains() { :; }\n", ""))
        result = self.load("test")
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("test.sh doesn't define platform_toolchains", result.stderr)

    def test_arch_by_our_names_only(self):
        write(os.path.join(self.dir, "test.sh"), ENTRY)
        for arch in ("x64", "arm64"):
            self.assertEqual(self.load("test", f"check_arch {arch}").returncode, 0)
        result = self.load("test", "check_arch x86_64")
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("Test OS builds arm64 x64, not x86_64", result.stderr)

    def test_our_entries_name_architectures_arm64_or_x64(self):
        platforms = os.path.join(DESKTOP, "platforms")
        for name in check_patches.desktop_platforms():
            result = bash(f"source {shlex.quote(os.path.join(REPO, 'chromium', 'VERSIONS'))}\n"
                          f"load_platform {shlex.quote(platforms)} {name}\necho $PLATFORM_ARCHS")
            with self.subTest(platform=name):
                self.assertLessEqual(set(result.stdout.split()), {"arm64", "x64"})

    def test_unknown_arch(self):
        write(os.path.join(self.dir, "test.sh"), ENTRY)
        result = self.load("test", "check_arch riscv64")
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("Test OS builds arm64 x64, not riscv64", result.stderr)

    def test_our_entries_are_complete(self):
        # Every entry loads as fetch.sh and build.sh load it: after chromium/VERSIONS.
        platforms = os.path.join(DESKTOP, "platforms")
        names = check_patches.desktop_platforms()
        self.assertIn("mac", names)
        for name in names:
            with self.subTest(platform=name):
                result = bash(f"source {shlex.quote(os.path.join(REPO, 'chromium', 'VERSIONS'))}\n"
                              f"load_platform {shlex.quote(platforms)} {name}\n"
                              f'echo "$PLATFORM_REPO $PLATFORM_TAG"', check=False)
                self.assertEqual(result.returncode, 0, result.stderr)
                repo, tag = result.stdout.split()
                pins = check_patches.platform_pins(name)
                self.assertEqual((repo, tag), (pins["repo"], pins["tag"]))
                self.assertTrue(tag)
                self.assertTrue(os.path.exists(os.path.join(DESKTOP, "args", f"{name}.gn")),
                                f"desktop/args/{name}.gn")

    def test_our_entries_are_pinned_for_the_release_or_an_older_one(self):
        # Every platform repo's pinned tag is for the pinned ungoogled-chromium release, or for an
        # older one while that repo hasn't tagged it, and only then are its patches carried, as
        # fetch.sh requires: one Chromium version for every platform.
        platforms = os.path.join(DESKTOP, "platforms")
        for name in check_patches.desktop_platforms():
            with self.subTest(platform=name):
                carried = os.path.join(DESKTOP, "carried", name)
                result = bash(f"source {shlex.quote(os.path.join(REPO, 'chromium', 'VERSIONS'))}\n"
                              f"load_platform {shlex.quote(platforms)} {name}\n"
                              'check_platform_tag "$PLATFORM_TAG" "$UNGOOGLED_TAG" "$PLATFORM_LABEL" '
                              f"{shlex.quote(carried)}", check=False)
                self.assertEqual(result.returncode, 0, result.stderr)

    def test_carried_copies_are_for_platforms_we_have(self):
        carried = os.path.join(DESKTOP, "carried")
        platforms = {n[:-3] for n in os.listdir(os.path.join(DESKTOP, "platforms")) if n.endswith(".sh")}
        if os.path.isdir(carried):
            for name in os.listdir(carried):
                with self.subTest(carried=name):
                    self.assertIn(name, platforms)
                    self.assertTrue(os.path.isfile(os.path.join(carried, name, "patches", "series")) or
                                    os.path.isdir(os.path.join(carried, name, "patches")))


class PlatformTagTest(unittest.TestCase):
    def setUp(self):
        self.dir = tempfile.mkdtemp(prefix="lb-tag-")
        self.addCleanup(shutil.rmtree, self.dir)
        self.carried = os.path.join(self.dir, "carried", "test")

    def check(self, tag, ug="158.0.1.2-1"):
        return bash(f"check_platform_tag {shlex.quote(tag)} {ug} Test {shlex.quote(self.carried)}",
                    check=False)

    def test_the_release_itself_or_a_platform_revision_of_it(self):
        for tag in ("158.0.1.2-1", "158.0.1.2-1.1", "158.0.1.2-1.12"):
            with self.subTest(tag=tag):
                self.assertEqual(self.check(tag).returncode, 0, self.check(tag).stderr)

    def stamp(self, tag):
        os.makedirs(self.carried, exist_ok=True)
        with open(os.path.join(self.carried, "TAG"), "w") as f:
            f.write(tag + "\n")

    def test_an_older_release_while_its_repo_hasnt_tagged_this_one(self):
        for tag in ("157.0.1.2-1.1", "157.0.1.2-1", "158.0.1.2-0.3"):
            with self.subTest(tag=tag):
                self.stamp(tag)
                self.assertEqual(self.check(tag).returncode, 0, self.check(tag).stderr)
        # Even with nothing to carry: every patch may still apply.
        shutil.rmtree(self.carried)
        self.assertEqual(self.check("157.0.1.2-1.1").returncode, 0)

    def test_carried_copies_made_for_another_older_tag_stop_it(self):
        # The pin moved to a newer tag, still behind the release: the copies may miss its changes.
        self.stamp("157.0.1.2-1.1")
        result = self.check("157.0.5.6-1.1")
        self.assertNotEqual(result.returncode, 0)
        self.assertIn(f"{self.carried} holds copies of Test's patches made for its tag 157.0.1.2-1.1, "
                      f"not 157.0.5.6-1.1 (chromium/VERSIONS)", result.stderr)
        self.assertIn(f"write 157.0.5.6-1.1 to {self.carried}/TAG", result.stderr)

    def test_carried_copies_without_a_tag_stop_it(self):
        os.makedirs(self.carried)
        result = self.check("157.0.1.2-1.1")
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("made for its tag (none: no TAG file)", result.stderr)

    def test_a_tag_newer_than_the_pin_stops_it(self):
        self.stamp("157.0.5.6-1.1")
        self.assertNotEqual(self.check("157.0.1.2-1.1").returncode, 0)

    def test_spaces_and_line_ends_in_the_tag_dont_count(self):
        os.makedirs(self.carried)
        with open(os.path.join(self.carried, "TAG"), "w", newline="") as f:
            f.write(" 157.0.1.2-1.1\r\n\n")
        result = self.check("157.0.1.2-1.1")
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(bash(f"carried_tag {shlex.quote(self.carried)}").stdout, "157.0.1.2-1.1")

    def test_carried_tag_is_nothing_without_a_tag_file(self):
        os.makedirs(self.carried)
        result = bash(f"carried_tag {shlex.quote(self.carried)}")
        self.assertEqual((result.returncode, result.stdout, result.stderr), (0, "", ""))

    def test_a_newer_release_or_no_release_stops_it(self):
        for tag in ("159.0.1.2-1.1", "158.0.1.2-10", "158.0.1.2-2", "158.0.1.2-1.x", "158.0.1.2-1.", ""):
            with self.subTest(tag=tag):
                result = self.check(tag)
                self.assertNotEqual(result.returncode, 0)
                self.assertIn("is for neither ungoogled-chromium 158.0.1.2-1 (chromium/VERSIONS) "
                              "nor an older release", result.stderr)
                self.assertIn("Test's", result.stderr)

    def test_carried_copies_once_its_repo_has_tagged_the_release_stop_it(self):
        os.makedirs(self.carried)
        result = self.check("158.0.1.2-1.1")
        self.assertNotEqual(result.returncode, 0)
        self.assertIn(f"Test's repo has tagged ungoogled-chromium 158.0.1.2-1 (158.0.1.2-1.1): "
                      f"delete {self.carried}", result.stderr)

    def test_release_older_answers_without_stopping(self):
        script = ('for t in 157.0.1.2-1.1 158.0.1.2-1 158.0.1.2-1.1 158.0.1.2-0.9 159.0.1.2-1; do\n'
                  '  if release_older "$t" 158.0.1.2-1; then echo "$t yes"; else echo "$t no"; fi\n'
                  'done')
        self.assertEqual(bash(script).stdout.split("\n")[:5],
                         ["157.0.1.2-1.1 yes", "158.0.1.2-1 no", "158.0.1.2-1.1 no",
                          "158.0.1.2-0.9 yes", "159.0.1.2-1 no"])

    def test_tag_is_for_answers_without_stopping(self):
        script = ('for t in 158.0.1.2-1 158.0.1.2-1.3 158.0.1.2-10 157.0.1.2-1.1; do\n'
                  '  if tag_is_for "$t" 158.0.1.2-1; then echo "$t yes"; else echo "$t no"; fi\n'
                  'done')
        self.assertEqual(bash(script).stdout.split("\n")[:4],
                         ["158.0.1.2-1 yes", "158.0.1.2-1.3 yes", "158.0.1.2-10 no", "157.0.1.2-1.1 no"])

    def test_a_dot_in_the_release_is_not_any_character(self):
        self.assertNotEqual(self.check("158x0.1.2-1", ug="158.0.1.2-1").returncode, 0)

    def test_only_tags_are_older(self):
        script = ('for t in 158x0.1.2-1 157.0.1-1 157.0.1.2 v157.0.1.2-1; do\n'
                  '  if release_older "$t" 158.0.1.2-1; then echo "$t yes"; else echo "$t no"; fi\n'
                  'done')
        self.assertEqual(bash(script).stdout.split()[1::2], ["no", "no", "no", "no"])

    def fetch(self, linux_tag, carried=False):
        repo = tempfile.mkdtemp(prefix="lb-fetch-")
        self.addCleanup(shutil.rmtree, repo)
        for rel in ("chromium/scripts/lib.sh", "desktop/scripts/fetch.sh", "desktop/platforms/linux.sh",
                    "desktop/platforms/mac.sh"):
            os.makedirs(os.path.dirname(os.path.join(repo, rel)), exist_ok=True)
            shutil.copy2(os.path.join(REPO, rel), os.path.join(repo, rel))
        write(os.path.join(repo, "chromium/VERSIONS"),
              "CHROMIUM_VERSION=158.0.1.2\nUNGOOGLED_TAG=158.0.1.2-1\n"
              f"UNGOOGLED_MACOS_TAG=158.0.1.2-1.1\nUNGOOGLED_LINUX_TAG={linux_tag}\n")
        if carried:
            write(os.path.join(repo, "desktop/carried/linux/patches/series"), "a.patch\n")
        result = subprocess.run(["bash", os.path.join(repo, "desktop/scripts/fetch.sh"), "--patches-only",
                                 "--platform", "linux"], capture_output=True, text=True,
                                env={k: v for k, v in os.environ.items() if k not in LIB_ENV})
        return repo, result

    def test_fetch_stops_before_it_downloads_anything(self):
        # A platform repo pinned for a newer release: fetch.sh stops before cloning or unpacking.
        repo, result = self.fetch("159.0.1.2-1")
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("Linux's ungoogled-chromium tag 159.0.1.2-1 is for neither ungoogled-chromium "
                      "158.0.1.2-1", result.stderr)
        self.assertFalse(os.path.exists(os.path.join(repo, "desktop/third_party")))
        self.assertFalse(os.path.exists(os.path.join(repo, "desktop/build")))

    def test_fetch_stops_on_stale_carried_copies_before_it_downloads_anything(self):
        repo, result = self.fetch("158.0.1.2-1", carried=True)
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("Linux's repo has tagged ungoogled-chromium 158.0.1.2-1", result.stderr)
        self.assertIn("desktop/carried/linux", result.stderr)
        self.assertFalse(os.path.exists(os.path.join(repo, "desktop/third_party")))


class RepointFilesTest(unittest.TestCase):
    def setUp(self):
        self.dir = tempfile.mkdtemp(prefix="lb-repoint-")
        self.addCleanup(shutil.rmtree, self.dir)
        self.a = os.path.join(self.dir, "a.gni")
        self.b = os.path.join(self.dir, "b.gni")
        write(self.a, '_esbuild = "/usr/bin/esbuild"\nother = "/usr/bin/esbuild"\n')
        write(self.b, 'nothing = "here"\n')

    def repoint(self, *args):
        return bash("repoint_files " + " ".join(shlex.quote(a) for a in args))

    def test_every_match_in_every_file(self):
        self.repoint("/usr/bin/esbuild", "/opt/x y/esbuild", self.a, self.b)
        with open(self.a) as f:
            self.assertEqual(f.read(), '_esbuild = "/opt/x y/esbuild"\nother = "/opt/x y/esbuild"\n')

    def test_a_file_that_doesnt_match_is_not_written(self):
        # Rewriting it would make the build see it as changed.
        os.utime(self.b, (1000000000, 1000000000))
        self.repoint("/usr/bin/esbuild", "/opt/esbuild", self.b)
        self.assertEqual(os.stat(self.b).st_mtime, 1000000000)

    def test_a_regex_across_lines(self):
        write(self.a, "path.join(\n    '/',\n    'usr',\n    'bin',\n    binaryName,\n)\n")
        self.repoint(r"'/',\s*'usr',\s*'bin',", "'/opt/tools',", self.a)
        with open(self.a) as f:
            self.assertEqual(f.read(), "path.join(\n    '/opt/tools',\n    binaryName,\n)\n")


class MacToolchainsTest(unittest.TestCase):
    """mac.sh's toolchains: Chromium's own clang and Rust, as on Linux (not the macOS repo's,
    which are its own Chromium release's), from the real address domain substitution rewrote;
    Node.js at the tree's version where Chromium looks for it on this Mac; and Dawn's Go."""

    def toolchains(self, host, call="platform_toolchains", python=None, check=True):
        tmp = tempfile.mkdtemp(prefix="lb-mac-")
        self.addCleanup(shutil.rmtree, tmp)
        self.pu = os.path.join(tmp, "pu")
        log = os.path.join(tmp, "calls")
        write(os.path.join(tmp, "pu", "retrieve_and_unpack_resource.py"),
              f"import sys\nopen({log!r}, 'a').write(' '.join(sys.argv[1:]) + '\\n')\n")
        logger = ("import os, sys\n"
                  f"open({log!r}, 'a').write(' '.join([sys.argv[0].split('/src/')[-1]] + sys.argv[1:]) + ' bucket='"
                  " + os.environ.get('CDS_CLANG_BUCKET_OVERRIDE', 'unset') + '\\n')\n")
        for rel in ("tools/clang/scripts/update.py", "tools/rust/update_rust.py"):
            write(os.path.join(tmp, "src", rel), logger)
        write(os.path.join(tmp, "bin", "uname"), f"#!/bin/sh\necho {host}\n", executable=True)
        mac = shlex.quote(os.path.join(DESKTOP, "platforms", "mac.sh"))
        # python3's own machine: the host's, unless the test says otherwise.
        stubs = (f"mac_python_machine() {{ echo {python or host}; }}\n"
                 f"tree_node() {{ echo \"tree_node $1 ${{2#$SRC/}}\" >> {shlex.quote(log)}; }}\n"
                 f"dawn_go() {{ echo \"dawn_go $*\" >> {shlex.quote(log)}; }}\n")
        self.result = bash(f"source {shlex.quote(os.path.join(REPO, 'chromium', 'VERSIONS'))}\nsource {mac}\n"
                           f"PU={shlex.quote(self.pu)}\nSRC={shlex.quote(os.path.join(tmp, 'src'))}\n"
                           f"{stubs}{call}",
                           env={"PATH": f"{tmp}/bin:{os.environ['PATH']}"}, check=check)
        if not os.path.exists(log):
            return []
        with open(log) as f:
            return f.read().splitlines()

    BUCKET = "https://commondatastorage.googleapis.com/chromium-browser-clang"

    def test_apple_silicon_gets_chromiums_toolchains_and_its_node(self):
        self.assertEqual(self.toolchains("arm64"), [
            f"tools/clang/scripts/update.py bucket={self.BUCKET}",
            f"tools/rust/update_rust.py bucket={self.BUCKET}",
            # clang's objdump package: llvm-otool, which the macOS linker driver runs.
            f"tools/clang/scripts/update.py --package=objdump bucket={self.BUCKET}",
            "tree_node darwin-arm64 third_party/node/mac_arm64/node-darwin-arm64",
            "dawn_go darwin",
        ])

    def test_intel_gets_chromiums_toolchains_and_its_node(self):
        self.assertEqual(self.toolchains("x86_64")[3:], [
            "tree_node darwin-x64 third_party/node/mac/node-darwin-x64",
            "dawn_go darwin",
        ])

    def test_the_macos_repos_toolchains_arent_used(self):
        # Its LLVM and Rust are its own Chromium release's: a repo behind ours would hold the
        # toolchain back too.
        calls = self.toolchains("arm64")
        self.assertFalse([c for c in calls if "platform-specific" in c])

    def test_a_python3_of_another_architecture_stops_it(self):
        # An Intel-only python3 on Apple silicon: Chromium's scripts would fetch Intel toolchains.
        calls = self.toolchains("arm64", python="x86_64", check=False)
        self.assertNotEqual(self.result.returncode, 0)
        self.assertIn("runs as x64 on this arm64 Mac", self.result.stderr)
        self.assertEqual(calls, [])

    def test_the_source_step_still_works_in_our_tree(self):
        # The source tarball still comes through the macOS repo's script, which works in its
        # build/src and imports its ungoogled-chromium: both are links to ours.
        self.toolchains("arm64", "platform_fetch_source arm64")
        self.assertEqual(os.readlink(os.path.join(self.pu, "build")), "../../build")
        self.assertEqual(os.readlink(os.path.join(self.pu, "ungoogled-chromium")),
                         "../ungoogled-chromium")

    def test_gn_is_bootstrapped_into_a_folder_that_may_not_exist_yet(self):
        # A fresh tree building only the other architecture has out/Default-x64, no out/Default.
        # The bootstrap stand-in, like gn's own, copies the binary without making the folder.
        src = tempfile.mkdtemp(prefix="lb-src-")
        write(os.path.join(src, "tools", "gn", "bootstrap", "bootstrap.py"),
              "#!/usr/bin/env python3\nimport sys\nopen(sys.argv[sys.argv.index('-o') + 1], 'w').write('gn')\n",
              executable=True)
        mac = shlex.quote(os.path.join(DESKTOP, "platforms", "mac.sh"))
        bash(f"source {shlex.quote(os.path.join(REPO, 'chromium', 'VERSIONS'))}\nsource {mac}\n"
             f"cd {shlex.quote(src)}\nmac_bootstrap_gn")
        self.assertTrue(os.path.isfile(os.path.join(src, "out", "Default", "gn")))

    def test_source_gets_the_macos_repo_name_for_the_architecture(self):
        # The macOS repo's script calls x64 x86_64.
        self.assertEqual(self.toolchains("arm64", "platform_fetch_source x64"),
                         ["--download --generic x86_64"])
        self.assertEqual(self.toolchains("arm64", "platform_fetch_source arm64"),
                         ["--download --generic arm64"])


class DawnGoTest(unittest.TestCase):
    """dawn_go: Go at the release Dawn's DEPS pins, for this host, where Dawn's source generator
    runs it, only with the checksum Go publishes for it. Stand-in curl and uname play the network
    and the machine; a curl that runs when the download cache has the files fails the test."""

    DEPS = "vars = {\n  'dawn_go_version': 'version:3@1.26.6',\n  'other_version': 'version:2@9.9',\n}\n"

    def setUp(self):
        self.tmp = tempfile.mkdtemp(prefix="lb-go-")
        self.addCleanup(shutil.rmtree, self.tmp)
        self.src = os.path.join(self.tmp, "src")
        self.cache = os.path.join(self.tmp, "build", "download_cache")
        self.served = os.path.join(self.tmp, "served")
        os.makedirs(self.cache)
        os.makedirs(self.served)
        write(os.path.join(self.src, "third_party", "dawn", "DEPS"), self.DEPS)
        self.curl_log = os.path.join(self.tmp, "curl")
        # curl -fsSL -o <file> <url>: serves the URL's last part from self.served, or fails like
        # curl -f.
        served = shlex.quote(self.served)
        write(os.path.join(self.tmp, "bin", "curl"),
              '#!/bin/bash\nurl="${@: -1}"; out="${@: -2:1}"\n'
              f'echo "$url" >> {shlex.quote(self.curl_log)}\n'
              f'[ -f {served}/"${{url##*/}}" ] || exit 22\n'
              f'cp {served}/"${{url##*/}}" "$out"\n', executable=True)
        self.host("x86_64")

    def host(self, machine):
        write(os.path.join(self.tmp, "bin", "uname"), f"#!/bin/sh\necho {machine}\n", executable=True)
        write(os.path.join(self.tmp, "bin", "sysctl"), "#!/bin/sh\nexit 1\n", executable=True)

    def archive(self, files=("bin/go",)):
        buf = io.BytesIO()
        with tarfile.open(fileobj=buf, mode="w:gz") as tar:
            for name in files:
                info = tarfile.TarInfo(f"go/{name}")
                info.size = 2
                info.mode = 0o755
                tar.addfile(info, io.BytesIO(b"go"))
        return buf.getvalue()

    def put(self, where, name, data, digest=None):
        with open(os.path.join(where, name), "wb") as f:
            f.write(data)
        with open(os.path.join(where, name + ".sha256"), "w") as f:
            f.write((digest or hashlib.sha256(data).hexdigest()) + "\n")

    def run_go(self, os_name="linux", check=True):
        build = shlex.quote(os.path.join(self.tmp, "build"))
        return bash(f"SRC={shlex.quote(self.src)}\nBUILD={build}\ndawn_go {os_name}",
                    env={"PATH": f"{self.tmp}/bin:{os.environ['PATH']}"}, check=check)

    def golang(self, folder):
        return os.path.join(self.src, "third_party", "dawn", "tools", "golang", folder)

    def curls(self):
        if not os.path.exists(self.curl_log):
            return []
        with open(self.curl_log) as f:
            return f.read().splitlines()

    def test_the_version_deps_pins(self):
        self.assertEqual(bash(f"SRC={shlex.quote(self.src)}\ndawn_go_version").stdout.strip(), "1.26.6")

    def test_no_pin_is_an_error(self):
        write(os.path.join(self.src, "third_party", "dawn", "DEPS"), "vars = {}\n")
        result = bash(f"SRC={shlex.quote(self.src)}\ndawn_go_version", check=False)
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("no dawn_go_version in", result.stderr)

    def test_downloaded_from_go_with_its_checksum_where_dawn_runs_it(self):
        self.put(self.served, "go1.26.6.linux-amd64.tar.gz", self.archive())
        self.run_go()
        self.assertTrue(os.access(os.path.join(self.golang("linux-amd64"), "bin", "go"), os.X_OK))
        self.assertEqual(self.curls(), [
            "https://dl.google.com/go/go1.26.6.linux-amd64.tar.gz.sha256",
            "https://dl.google.com/go/go1.26.6.linux-amd64.tar.gz",
        ])
        self.assertTrue(os.path.exists(os.path.join(self.cache, "go1.26.6.linux-amd64.tar.gz")))

    def test_the_download_cache_is_used_and_an_old_copy_replaced(self):
        self.put(self.cache, "go1.26.6.linux-amd64.tar.gz", self.archive())
        write(os.path.join(self.golang("linux-amd64"), "stale"), "old")
        self.run_go()
        self.assertEqual(self.curls(), [])
        self.assertEqual(sorted(os.listdir(self.golang("linux-amd64"))), ["bin"])

    def test_each_host_gets_its_own_go_in_dawns_folder_for_it(self):
        for machine, os_name, name, folder in (
                ("arm64", "darwin", "go1.26.6.darwin-arm64.tar.gz", "mac-arm64"),
                ("x86_64", "darwin", "go1.26.6.darwin-amd64.tar.gz", "mac-amd64"),
                ("aarch64", "linux", "go1.26.6.linux-arm64.tar.gz", "linux-arm64")):
            with self.subTest(machine=machine, os=os_name):
                self.host(machine)
                self.put(self.cache, name, self.archive())
                self.run_go(os_name)
                self.assertTrue(os.access(os.path.join(self.golang(folder), "bin", "go"), os.X_OK))

    def test_a_file_that_doesnt_match_the_checksum_stops_it_and_is_deleted(self):
        self.put(self.cache, "go1.26.6.linux-amd64.tar.gz", self.archive(), digest="1" * 64)
        result = self.run_go(check=False)
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("doesn't match Go's checksum", result.stderr)
        self.assertEqual(os.listdir(self.cache), [])
        self.assertFalse(os.path.exists(self.golang("linux-amd64")))

    def test_a_failed_download_stops_it_and_leaves_nothing(self):
        result = self.run_go(check=False)
        self.assertNotEqual(result.returncode, 0)
        self.assertEqual(os.listdir(self.cache), [])

    def test_an_archive_without_go_stops_it(self):
        self.put(self.cache, "go1.26.6.linux-amd64.tar.gz", self.archive(files=("README",)))
        result = self.run_go(check=False)
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("has no bin/go", result.stderr)

    def test_only_linux_and_darwin(self):
        result = self.run_go("windows", check=False)
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("linux or darwin, not windows", result.stderr)


class ScriptArgumentsTest(unittest.TestCase):
    """The build scripts' --arch handling, through their refusals: nothing is built, packaged or
    launched. The folder a valid arch picks is out_dir's (GnArgsTest)."""

    def run_script(self, *args):
        env = {k: v for k, v in os.environ.items() if k != "CI"}
        return subprocess.run(["bash", os.path.join(DESKTOP, "scripts", args[0]), *args[1:]],
                              capture_output=True, text=True, env=env)

    def refused(self, needle, *args):
        result = self.run_script(*args)
        self.assertNotEqual(result.returncode, 0, args)
        self.assertIn(needle, result.stderr, args)

    def host(self):
        return bash("host_arch").stdout.strip()

    def other(self):
        return "x64" if self.host() == "arm64" else "arm64"

    def test_only_our_architecture_names(self):
        for script in (["build.sh", "--platform", "mac"], ["run.sh", "--arch"],
                       ["package-macos.sh", "--arch"]):
            with self.subTest(script=script[0]):
                self.refused("x86_64", *script, "x86_64")

    def test_arch_needs_a_value(self):
        self.refused("--arch needs an architecture", "run.sh", "--arch")
        self.refused("usage: package-macos.sh", "package-macos.sh", "--arch")

    def test_build_package_passes_the_architecture_on(self):
        # build.sh --package <arch> runs package-macos.sh --arch <arch>, which checks the name.
        self.refused("an architecture is arm64 or x64, not x86_64",
                     "build.sh", "--platform", "mac", "--package", "x86_64")

    def test_another_architecture_has_its_own_folder(self):
        other = self.other()
        app = os.path.join(DESKTOP, "build", "src", "out", f"Default-{other}", "Little Browser.app")
        if os.path.exists(app):
            self.skipTest(f"{app} is built here; the scripts would use it")
        self.refused(f"out/Default-{other}/Little Browser.app", "package-macos.sh", "--arch", other)
        # run.sh starts this machine's platform's build: the app on macOS, chrome on Linux.
        build = "Little Browser.app" if sys.platform == "darwin" else "chrome"
        self.refused(f"out/Default-{other}/{build} not built", "run.sh", "--arch", other)

    @unittest.skipUnless(sys.platform == "darwin", "fetch.sh runs on macOS only")
    def test_fetch_takes_our_names_only(self):
        self.refused("macOS builds arm64 x64, not x86_64", "fetch.sh", "--toolchains-only", "x86_64")


if __name__ == "__main__":
    unittest.main()
