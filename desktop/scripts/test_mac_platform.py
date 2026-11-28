# This Source Code Form is subject to the terms of the Mozilla Public
# License, v. 2.0. If a copy of the MPL was not distributed with this
# file, You can obtain one at https://mozilla.org/MPL/2.0/.
"""Tests for the macOS platform entry (desktop/platforms/mac.sh). The Metal check runs the Metal
compiler rather than only finding it, and when that fails it shows what xcrun said; the DevTools
tool paths follow the tsc and esbuild on PATH rather than Apple silicon's Homebrew. Stand-in tools
on PATH play the machine."""

import os
import shutil
import stat
import subprocess
import tempfile
import unittest

SCRIPTS = os.path.dirname(os.path.abspath(__file__))
REPO = os.path.dirname(os.path.dirname(SCRIPTS))


class MetalCheckTest(unittest.TestCase):
    def setUp(self):
        self.bin = tempfile.mkdtemp(prefix="lb-mac-metal-")
        self.addCleanup(shutil.rmtree, self.bin)

    def fake_xcrun(self, body):
        path = os.path.join(self.bin, "xcrun")
        with open(path, "w") as f:
            f.write("#!/bin/bash\n" + body + "\n")
        os.chmod(path, os.stat(path).st_mode | stat.S_IXUSR)

    def check(self):
        script = (
            f'source "{REPO}/chromium/scripts/lib.sh"; '
            f'source "{REPO}/desktop/platforms/mac.sh"; '
            "mac_check_metal && echo passed"
        )
        env = dict(os.environ, PATH=self.bin + os.pathsep + os.environ["PATH"])
        return subprocess.run(["bash", "-c", script], env=env, capture_output=True, text=True)

    def test_passes_when_metal_runs(self):
        self.fake_xcrun('[ "$1 $2" = "metal --version" ] && echo "Apple metal version 32023"')
        result = self.check()
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(result.stdout.strip(), "passed")

    def test_runs_metal_rather_than_finding_it(self):
        # `xcrun -f metal` finds a stub without the toolchain; only running it tells.
        self.fake_xcrun('[ "$1" = "-f" ] && { echo /usr/bin/metal; exit 0; }; exit 1')
        result = self.check()
        self.assertNotEqual(result.returncode, 0)
        self.assertNotIn("passed", result.stdout)

    def test_failure_shows_xcruns_output_and_the_hint(self):
        self.fake_xcrun('echo "error: cannot execute tool metal due to missing Metal Toolchain" >&2; exit 72')
        result = self.check()
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("missing Metal Toolchain", result.stderr)
        self.assertIn("xcodebuild -downloadComponent MetalToolchain", result.stderr)


UPSTREAM_MACOS_PATCHES = os.path.join(
    REPO, "desktop", "third_party", "ungoogled-chromium-macos", "patches", "ungoogled-chromium", "macos"
)
DT = "third_party/devtools-frontend/src/"

# The lines of upstream's fix-typescript.patch and fix-esbuild.patch that name Homebrew, per file,
# as those patches leave them; UpstreamPatchesTest checks they still say this.
PATCHED = {
    DT + "scripts/build/typescript/typescript_vars.gni": '  tsc_binary = "/opt/homebrew/bin/tsc"\n',
    DT + "third_party/typescript/typescript.py": '    return "/opt/homebrew/bin/tsc"\n',
    DT + "scripts/build/ninja/bundle.gni": '    _esbuild = "/opt/homebrew/bin/esbuild"\n',
    DT + "scripts/devtools_paths.py": "    return '/opt/homebrew/bin/esbuild'\n",
    DT + "scripts/build/esbuild.js": (
        "process.env.ESBUILD_BINARY_PATH = path.join(\n"
        "    '/',\n"
        "    'opt',\n"
        "    'homebrew',\n"
        "    'bin',\n"
        "    binaryName,\n"
        ");\n"
    ),
}


def patched_lines(patch):
    """{file: the lines a patch adds or keeps as context} for each file in it."""
    files, current = {}, None
    with open(patch) as f:
        for line in f:
            if line.startswith("+++ "):
                current = line.strip().removeprefix("+++ b/")
                files[current] = ""
            elif current and line.startswith(("+", " ")):
                files[current] += line[1:]
    return files


@unittest.skipUnless(os.path.isdir(UPSTREAM_MACOS_PATCHES), "the macOS repo isn't fetched")
class UpstreamPatchesTest(unittest.TestCase):
    """The pinned macOS repo still names Homebrew in these files, in these words."""

    def test_patches_name_homebrew_as_the_fixtures_do(self):
        found = {}
        for name in ("fix-typescript.patch", "fix-esbuild.patch"):
            for path, text in patched_lines(os.path.join(UPSTREAM_MACOS_PATCHES, name)).items():
                if "homebrew" in text:
                    found[path] = text
        self.assertEqual(sorted(found), sorted(PATCHED))
        for path, fixture in PATCHED.items():
            self.assertIn(fixture, found[path], path)


class DevtoolsToolsTest(unittest.TestCase):
    """mac_devtools_tools over the DevTools files as upstream's patches leave them, on an Intel
    Mac whose Homebrew is in /usr/local."""

    def setUp(self):
        self.root = tempfile.mkdtemp(prefix="lb-mac-devtools-")
        self.addCleanup(shutil.rmtree, self.root)
        self.src = os.path.join(self.root, "src")
        self.bin = os.path.join(self.root, "usr-local-bin")
        os.makedirs(self.bin)
        self.files = {}
        for path, text in PATCHED.items():
            full = os.path.join(self.src, path)
            os.makedirs(os.path.dirname(full), exist_ok=True)
            with open(full, "w") as f:
                f.write(text)
            self.files[path] = full

    def tool(self, name):
        path = os.path.join(self.bin, name)
        with open(path, "w") as f:
            f.write("#!/bin/sh\n")
        os.chmod(path, 0o755)

    def run_it(self):
        script = (
            f'source "{REPO}/chromium/scripts/lib.sh"; '
            f'source "{REPO}/desktop/platforms/mac.sh"; '
            "mac_devtools_tools && echo passed"
        )
        env = dict(os.environ, PATH=os.pathsep.join([self.bin, "/usr/bin", "/bin"]))
        return subprocess.run(["bash", "-c", script], cwd=self.src, env=env, capture_output=True, text=True)

    def read(self, path):
        with open(self.files[path]) as f:
            return f.read()

    def test_points_every_file_at_the_tools_on_path(self):
        self.tool("tsc")
        self.tool("esbuild")
        result = self.run_it()
        self.assertEqual(result.returncode, 0, result.stderr)
        for path in self.files:
            self.assertNotIn("homebrew", self.read(path), path)
        self.assertEqual(self.read(DT + "scripts/build/typescript/typescript_vars.gni"),
                         f'  tsc_binary = "{self.bin}/tsc"\n')
        self.assertEqual(self.read(DT + "third_party/typescript/typescript.py"), f'    return "{self.bin}/tsc"\n')
        self.assertEqual(self.read(DT + "scripts/build/ninja/bundle.gni"), f'    _esbuild = "{self.bin}/esbuild"\n')
        self.assertEqual(self.read(DT + "scripts/devtools_paths.py"), f"    return '{self.bin}/esbuild'\n")
        self.assertEqual(
            self.read(DT + "scripts/build/esbuild.js"),
            f"process.env.ESBUILD_BINARY_PATH = path.join(\n    '{self.bin}',\n    binaryName,\n);\n",
        )

    def test_a_second_run_writes_nothing(self):
        self.tool("tsc")
        self.tool("esbuild")
        self.assertEqual(self.run_it().returncode, 0)
        for f in self.files.values():
            os.utime(f, ns=(1, 1))
        self.assertEqual(self.run_it().returncode, 0)
        for p, f in self.files.items():
            self.assertEqual(os.stat(f).st_mtime_ns, 1, p)

    def test_stops_when_tsc_is_missing(self):
        self.tool("esbuild")
        result = self.run_it()
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("brew install typescript", result.stderr)

    def test_stops_when_esbuild_is_missing(self):
        self.tool("tsc")
        result = self.run_it()
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("brew install esbuild", result.stderr)


if __name__ == "__main__":
    unittest.main()
