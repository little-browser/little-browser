# This Source Code Form is subject to the terms of the Mozilla Public
# License, v. 2.0. If a copy of the MPL was not distributed with this
# file, You can obtain one at https://mozilla.org/MPL/2.0/.
"""Tests for build-core.sh with stand-ins for cargo and xcodebuild: a copy of the script in a
stand-in ios/ folder, so no Rust or Xcode build runs. The script runs under /bin/bash, which is
bash 3.2 on a Mac, the bash it meets there, and from outside the crate, as CI and the README run
it."""

import os
import shutil
import stat
import subprocess
import tempfile
import unittest

SCRIPTS = os.path.dirname(os.path.abspath(__file__))
SCRIPT = os.path.join(SCRIPTS, "build-core.sh")

# Logs its arguments, working directory, deployment target and target directory. `cargo build` leaves the static
# library where cargo puts it for --target; `cargo run` plays uniffi-bindgen, whose library mode
# reads `cargo metadata` in the working directory, so it fails outside the crate as the real one
# does.
FAKE_CARGO = r"""#!/bin/sh
echo "cargo $* | in $PWD | iOS $IPHONEOS_DEPLOYMENT_TARGET | target dir $CARGO_TARGET_DIR" >> "$LOG"
command="$1"
manifest="" target="" profile=debug out=""
while [ $# -gt 0 ]; do
  case "$1" in
    --manifest-path) manifest="$2"; shift 2 ;;
    --target) target="$2"; shift 2 ;;
    --out-dir) out="$2"; shift 2 ;;
    --release) profile=release; shift ;;
    *) shift ;;
  esac
done
case "$command" in
  build)
    [ -n "$FAIL_BUILD" ] && { echo "error[E0001]: it broke" >&2; exit 101; }
    dir="${CARGO_TARGET_DIR:-$(dirname "$manifest")/target}/$target/$profile"
    mkdir -p "$dir"
    echo "$target $profile" > "$dir/liblb_core_ffi.a"
    ;;
  run)
    [ -f Cargo.toml ] || { echo "error: could not find Cargo.toml in $PWD" >&2; exit 101; }
    mkdir -p "$out"
    echo "header" > "$out/LBCoreFFI.h"
    echo "module map" > "$out/LBCoreFFI.modulemap"
    echo "// LBCore" > "$out/LBCore.swift"
    ;;
esac
"""

# Logs its arguments and makes the -output folder.
FAKE_XCODEBUILD = r"""#!/bin/sh
echo "xcodebuild $*" >> "$LOG"
out=""
while [ $# -gt 0 ]; do
  case "$1" in -output) out="$2"; shift 2 ;; *) shift ;; esac
done
mkdir -p "$out"
"""


def write(path, text, executable=False):
    os.makedirs(os.path.dirname(path), exist_ok=True)
    with open(path, "w") as f:
        f.write(text)
    if executable:
        os.chmod(path, os.stat(path).st_mode | stat.S_IXUSR)


class BuildCoreTest(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.mkdtemp(prefix="lb-build-core-")
        self.addCleanup(shutil.rmtree, self.tmp)
        # ios/ as a checkout has it: the crate, and LBCore without its generated Sources folder,
        # which git doesn't keep.
        self.ios = os.path.join(self.tmp, "ios")
        self.ffi = os.path.join(self.ios, "lb-core-ffi")
        self.package = os.path.join(self.ios, "LBCore")
        write(os.path.join(self.ffi, "Cargo.toml"), '[package]\nname = "lb-core-ffi"\n')
        write(os.path.join(self.package, "Package.swift"), "// LBCore\n")
        os.makedirs(os.path.join(self.ios, "scripts"))
        shutil.copy(SCRIPT, os.path.join(self.ios, "scripts"))
        self.bin = os.path.join(self.tmp, "bin")
        write(os.path.join(self.bin, "cargo"), FAKE_CARGO, executable=True)
        write(os.path.join(self.bin, "xcodebuild"), FAKE_XCODEBUILD, executable=True)
        self.log = os.path.join(self.tmp, "log")

    def run_script(self, *args, **env):
        environment = dict(
            os.environ, PATH=self.bin + os.pathsep + os.environ["PATH"], LOG=self.log, **env)
        return subprocess.run(
            ["/bin/bash", os.path.join(self.ios, "scripts", "build-core.sh"), *args],
            cwd=self.tmp, env=environment, capture_output=True, text=True)

    def logged(self):
        with open(self.log) as f:
            return f.read().splitlines()

    def read(self, *path):
        with open(os.path.join(*path)) as f:
            return f.read()

    def test_release_builds_the_xcframework_and_its_swift(self):
        result = self.run_script()
        self.assertEqual(result.returncode, 0, result.stderr)
        builds = [line for line in self.logged() if line.startswith("cargo build")]
        self.assertEqual(len(builds), 2)
        for target, line in zip(["aarch64-apple-ios", "aarch64-apple-ios-sim"], builds):
            self.assertIn(f"cargo build --locked --manifest-path {self.ffi}/Cargo.toml --lib", line)
            self.assertIn(f"--target {target} --release |", line)
            self.assertIn("| iOS 18.0 |", line)
        create = next(line for line in self.logged() if line.startswith("xcodebuild"))
        for target in ["aarch64-apple-ios", "aarch64-apple-ios-sim"]:
            self.assertIn(f"{self.ffi}/target/{target}/release/liblb_core_ffi.a", create)
        self.assertIn(f"-output {self.package}/LBCoreFFI.xcframework", create)
        self.assertEqual(
            self.read(self.package, "Sources", "LBCore", "LBCore.swift"), "// LBCore\n")
        self.assertEqual(
            self.read(self.ffi, "target", "ios", "headers", "module.modulemap"), "module map\n")

    def test_debug_builds_without_a_profile_flag(self):
        # macOS's bash 3.2 calls an empty array unbound under `set -u`.
        result = self.run_script("--debug")
        self.assertEqual(result.returncode, 0, result.stderr)
        builds = [line for line in self.logged() if line.startswith("cargo build")]
        self.assertEqual(len(builds), 2)
        for line in builds:
            self.assertNotIn("--release", line)
        create = next(line for line in self.logged() if line.startswith("xcodebuild"))
        self.assertIn(f"{self.ffi}/target/aarch64-apple-ios-sim/debug/liblb_core_ffi.a", create)
        self.assertIn("(debug)", result.stdout)

    def test_the_generator_runs_in_the_crate(self):
        # uniffi-bindgen finds uniffi.toml through `cargo metadata`, which reads the working
        # directory; the script runs from anywhere.
        result = self.run_script()
        self.assertEqual(result.returncode, 0, result.stderr)
        run = next(line for line in self.logged() if line.startswith("cargo run"))
        self.assertIn(f"| in {self.ffi} |", run)
        # Only the generator takes UniFFI's command line.
        self.assertIn("cargo run --locked --features cli --bin uniffi-bindgen -- generate", run)
        self.assertIn(
            f"--library {self.ffi}/target/aarch64-apple-ios-sim/release/liblb_core_ffi.a", run)

    def test_a_target_dir_of_the_developers_is_overridden(self):
        result = self.run_script(CARGO_TARGET_DIR=os.path.join(self.tmp, "elsewhere"))
        self.assertEqual(result.returncode, 0, result.stderr)
        for line in self.logged():
            if line.startswith("cargo"):
                self.assertTrue(line.endswith(f"| target dir {self.ffi}/target"), line)
        self.assertFalse(os.path.exists(os.path.join(self.tmp, "elsewhere")))

    def test_a_failed_build_stops_before_the_xcframework(self):
        result = self.run_script(FAIL_BUILD="1")
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("it broke", result.stderr)
        self.assertFalse(any(line.startswith("xcodebuild") for line in self.logged()))
        self.assertFalse(os.path.exists(os.path.join(self.package, "LBCoreFFI.xcframework")))

    def test_an_unknown_argument_shows_the_usage(self):
        result = self.run_script("--fast")
        self.assertEqual(result.returncode, 2)
        self.assertIn("usage:", result.stderr)
        self.assertFalse(os.path.exists(self.log))


if __name__ == "__main__":
    unittest.main()
