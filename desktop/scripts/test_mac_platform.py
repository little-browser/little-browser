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


class BootstrapGnTest(unittest.TestCase):
    """mac_bootstrap_gn: gn's bootstrap gets the Mac's compiler, since without CXX it fetches its
    own with cipd, and the output folder is made for it; a gn already built is kept."""

    def setUp(self):
        self.src = tempfile.mkdtemp(prefix="lb-mac-gn-")
        self.addCleanup(shutil.rmtree, self.src)
        boot = os.path.join(self.src, "tools", "gn", "bootstrap", "bootstrap.py")
        os.makedirs(os.path.dirname(boot))
        with open(boot, "w") as f:
            f.write("#!/usr/bin/env python3\nimport os, sys\n"
                    "out = sys.argv[sys.argv.index('-o') + 1]\n"
                    "open(out, 'w').write(os.environ.get('CXX', '-') + ' ' + os.environ.get('AR', '-'))\n"
                    "os.chmod(out, 0o755)\n")
        os.chmod(boot, 0o755)
        self.gn = os.path.join(self.src, "out", "Default", "gn")

    def run_it(self):
        script = (f'source "{REPO}/chromium/scripts/lib.sh"; source "{REPO}/desktop/platforms/mac.sh"; '
                  "mac_bootstrap_gn")
        env = {k: v for k, v in os.environ.items() if k not in ("CXX", "AR")}
        return subprocess.run(["bash", "-c", script], cwd=self.src, env=env, capture_output=True,
                              text=True)

    def test_builds_gn_with_the_macs_compiler(self):
        result = self.run_it()
        self.assertEqual(result.returncode, 0, result.stderr)
        with open(self.gn) as f:
            self.assertEqual(f.read(), "clang++ ar")

    def test_a_built_gn_is_kept(self):
        os.makedirs(os.path.dirname(self.gn))
        with open(self.gn, "w") as f:
            f.write("built")
        os.chmod(self.gn, 0o755)
        result = self.run_it()
        self.assertEqual(result.returncode, 0, result.stderr)
        with open(self.gn) as f:
            self.assertEqual(f.read(), "built")


class RunTest(unittest.TestCase):
    """run.sh's macOS hook: the app with the developer profile and the mock keychain."""

    def run_hook(self, out, *args):
        script = (f'source "{REPO}/chromium/scripts/lib.sh"; source "{REPO}/desktop/platforms/mac.sh"; '
                  f'platform_run "$@"')
        return subprocess.run(["bash", "-c", script, "-", out, "/p", " --dev x64", *args],
                              capture_output=True, text=True)

    def test_starts_the_app_with_the_profile_and_the_mock_keychain(self):
        out = tempfile.mkdtemp(prefix="lb-mac-run-")
        self.addCleanup(shutil.rmtree, out)
        exe = os.path.join(out, "Little Browser.app", "Contents", "MacOS", "Little Browser")
        os.makedirs(os.path.dirname(exe))
        with open(exe, "w") as f:
            f.write('#!/bin/sh\nprintf "[%s]" "$@"\n')
        os.chmod(exe, 0o755)
        result = self.run_hook(out, "https://example.org")
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(result.stdout, "[--user-data-dir=/p][--use-mock-keychain][https://example.org]")

    def test_an_unbuilt_app_names_the_build_command(self):
        result = self.run_hook("/nonexistent/out")
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("/nonexistent/out/Little Browser.app not built", result.stderr)
        self.assertIn("desktop/scripts/build.sh --dev x64", result.stderr)

class ToolchainCertificatesTest(unittest.TestCase):
    """Chromium's toolchain downloads (platform_toolchains) check HTTPS against macOS's own
    certificate bundle, whichever python3 runs them: a python.org one has none of its own."""

    def toolchains(self, bundle, env_cert=None):
        # The downloads stand in as functions that print what Python would be given.
        script = (f'source "{REPO}/chromium/scripts/lib.sh"; source "{REPO}/desktop/platforms/mac.sh"; '
                  f'MAC_CA_BUNDLE="$1"; host_arch() {{ echo arm64; }}; mac_python_machine() {{ echo arm64; }}; '
                  'mac_node_dist() { :; }; mac_node_dir() { :; }; tree_node() { :; }; dawn_go() { :; }; '
                  'chromium_toolchains() { python3 -c "import os; print(os.environ.get(\'SSL_CERT_FILE\', \'none\'))"; }; '
                  'platform_toolchains')
        env = {k: v for k, v in os.environ.items() if k != "SSL_CERT_FILE"}
        if env_cert is not None:
            env["SSL_CERT_FILE"] = env_cert
        return subprocess.run(["bash", "-c", script, "-", bundle], env=env, capture_output=True,
                              text=True, check=True).stdout.strip()

    def test_python_gets_macos_bundle(self):
        with tempfile.NamedTemporaryFile(suffix=".pem") as bundle:
            self.assertEqual(self.toolchains(bundle.name), bundle.name)

    def test_a_bundle_already_chosen_stays(self):
        with tempfile.NamedTemporaryFile(suffix=".pem") as bundle:
            self.assertEqual(self.toolchains(bundle.name, env_cert="/chosen.pem"), "/chosen.pem")

    def test_no_bundle_leaves_python_its_own(self):
        self.assertEqual(self.toolchains("/nonexistent/cert.pem"), "none")


DESKTOP = os.path.join(REPO, "desktop")
LIB = os.path.join(REPO, "chromium", "scripts", "lib.sh")

# The macOS repo's flags as they are for its own toolchain (flags.macos.gn).
MAC_REPO_RUST_FLAGS = (
    'added_rust_stdlib_libs=["addr2line", "adler2", "gimli", "miniz_oxide"]\n'
    'enable_rust=true\nrust_crubit_root="//third_party/rust-toolchain/crubit"\n')

# The macOS repo's patches that fit only its own LLVM and Rust (desktop/patches/ungoogled-exclude.txt).
TOOLCHAIN_PATCHES = [
    "ungoogled-chromium/macos/fix-build-with-rust.patch",
    "ungoogled-chromium/macos/disable-clang-version-check.patch",
    "ungoogled-chromium/macos/build-bindgen.patch",
    "ungoogled-chromium/macos/build-bindgen-target-override.patch",
    "ungoogled-chromium/macos/bindgen-disable-static.patch",
]


class ChromiumToolchainTest(unittest.TestCase):
    """macOS builds with Chromium's own clang and Rust (mac.sh's platform_toolchains), so the macOS
    repo's flags and patches for its own toolchain don't apply."""

    def merged(self, flags):
        result = subprocess.run(
            ["bash", "-c", f'source "{LIB}"; merge_gn_args "$@"', "-", flags,
             os.path.join(DESKTOP, "args", "common.gn"), os.path.join(DESKTOP, "args", "mac.gn")],
            capture_output=True, text=True, check=True)
        return dict(line.split(" = ", 1) for line in result.stdout.splitlines())

    def test_chromiums_rust_toolchain_over_the_macos_repos(self):
        with tempfile.NamedTemporaryFile("w", suffix=".gn", delete=False) as f:
            f.write(MAC_REPO_RUST_FLAGS)
        self.addCleanup(os.remove, f.name)
        merged = self.merged(f.name)
        self.assertEqual(merged["rust_crubit_root"], '""')
        # Chromium's std lists its own crates; the repo's extra ones are for its nightly Rust.
        self.assertEqual(merged["added_rust_stdlib_libs"], "[]")
        self.assertNotIn("rust_sysroot_absolute", merged)

    def test_its_toolchain_patches_are_skipped(self):
        with open(os.path.join(DESKTOP, "patches", "ungoogled-exclude.txt")) as f:
            excluded = {l.strip() for l in f if l.strip() and not l.startswith("#")}
        for patch in TOOLCHAIN_PATCHES:
            with self.subTest(patch=patch):
                self.assertIn(patch, excluded)

    def test_they_are_the_macos_repos_own(self):
        # A renamed patch would come back in unnoticed: each name is in the repo's series.
        series = os.path.join(DESKTOP, "third_party", "ungoogled-chromium-macos", "patches", "series")
        if not os.path.exists(series):
            self.skipTest("no macOS repo checkout (fetch.sh clones it)")
        with open(series) as f:
            listed = {l.split("#", 1)[0].strip() for l in f}
        for patch in TOOLCHAIN_PATCHES:
            with self.subTest(patch=patch):
                self.assertIn(patch, listed)


if __name__ == "__main__":
    unittest.main()
