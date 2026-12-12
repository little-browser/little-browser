# This Source Code Form is subject to the terms of the Mozilla Public
# License, v. 2.0. If a copy of the MPL was not distributed with this
# file, You can obtain one at https://mozilla.org/MPL/2.0/.
"""The Linux desktop CI path: the linux-x64 and linux-arm64 build jobs in .gitlab-ci.yml (one per
architecture linux.sh builds, both on x64 runners; the unit tests built in the browser's build;
every script they run among the files that start them), the arm64 tests natively on a Graviton
runner from the build job's artifacts, linux-build-host.sh's desktop packages, and
linux-unit-tests.sh, which runs the tests of a build on a machine of its architecture. Stand-in
tools on PATH play the machine."""

import os
import re
import shlex
import shutil
import stat
import subprocess
import tempfile
import unittest

SCRIPTS = os.path.dirname(os.path.abspath(__file__))
REPO = os.path.dirname(os.path.dirname(SCRIPTS))
DESKTOP = os.path.join(REPO, "desktop")


def jobs(ci):
    """Top-level keys of a GitLab CI file, each with the text of its block."""
    parts = re.split(r"(?m)^([.\w-]+):\n", ci)
    return dict(zip(parts[1::2], parts[2::2]))


def steps(block, key):
    """The lines of a job's script-like list (script, before_script), without "- "."""
    section = re.search(rf"(?m)^  {key}:\n((?:    - .*\n)+)", block).group(1)
    return [line[6:] for line in section.splitlines()]


def write(path, text, executable=False):
    os.makedirs(os.path.dirname(path), exist_ok=True)
    with open(path, "w") as f:
        f.write(text)
    if executable:
        os.chmod(path, os.stat(path).st_mode | stat.S_IXUSR)


def unit_tests_targets():
    with open(os.path.join(SCRIPTS, "linux-unit-tests.sh")) as f:
        return re.search(r"(?m)^TESTS=\(([^)]*)\)$", f.read()).group(1).split()


class LinuxCiTest(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        with open(os.path.join(REPO, ".gitlab-ci.yml")) as f:
            cls.jobs = jobs(f.read())

    def arch(self, job):
        block = self.jobs[job]
        self.assertRegex(block, r"(?m)^  extends: \.linux-desktop$", job)
        return re.search(r"(?m)^    LB_ARCH: (\S+)$", block).group(1)

    def test_a_build_job_per_architecture_linux_builds(self):
        result = subprocess.run(
            ["bash", "-c", f"source {shlex.quote(os.path.join(REPO, 'chromium/VERSIONS'))}; "
             f"source {shlex.quote(os.path.join(REPO, 'chromium/scripts/lib.sh'))}; "
             f"load_platform {shlex.quote(os.path.join(DESKTOP, 'platforms'))} linux; echo $PLATFORM_ARCHS"],
            capture_output=True, text=True, check=True)
        linux = sorted(j for j in self.jobs if re.fullmatch(r"linux-(x64|arm64)", j))
        self.assertEqual(sorted(self.arch(j) for j in linux), sorted(result.stdout.split()))
        for job in linux:
            self.assertEqual(job, f"linux-{self.arch(job)}")

    def test_the_template_builds_the_browser_with_its_tests_on_x64(self):
        block = self.jobs[".linux-desktop"]
        self.assertRegex(block, r"(?m)^  extends: \.linux-chromium$")   # the x64 build runners
        self.assertEqual(steps(block, "before_script"), ["desktop/scripts/linux-build-host.sh desktop"])
        script = steps(block, "script")
        self.assertEqual(script[0], 'desktop/scripts/fetch.sh "$LB_ARCH"')
        build = re.fullmatch(r'LB_EXTRA_TARGETS="([^"]*)" desktop/scripts/build\.sh "\$LB_ARCH"', script[-1])
        self.assertTrue(build, script[-1])
        # Every test linux-unit-tests.sh runs is built in the browser's build, with its cache setup.
        self.assertEqual(build.group(1).split(), unit_tests_targets())

    def test_x64_runs_its_tests_after_its_build(self):
        self.assertEqual(steps(self.jobs["linux-x64"], "script"),
                         ["!reference [.linux-desktop, script]", "desktop/scripts/linux-unit-tests.sh x64"])

    def test_arm64s_tests_run_natively_from_its_build(self):
        build = self.jobs["linux-arm64"]
        self.assertNotRegex(build, r"(?m)^  script:")   # it can't run them on x64
        artifacts = re.findall(r"(?m)^      - (\S+)$", build)
        for t in unit_tests_targets():
            self.assertIn(f"desktop/build/src/out/Default-arm64/{t}", artifacts)
        self.assertIn("desktop/build/src/build/install-build-deps.py", artifacts)
        tests = self.jobs["linux-arm64-tests"]
        self.assertRegex(tests, r"(?m)^  tags: \[lb-linux-arm64-build\]$")
        self.assertRegex(tests, r"(?m)^  needs: \[linux-arm64\]$")
        self.assertRegex(tests, r"(?m)^  rules: !reference \[\.linux-desktop, rules\]$")
        self.assertEqual(steps(tests, "before_script"), ["desktop/scripts/linux-build-host.sh"])
        self.assertEqual(steps(tests, "script"), [
            "python3 desktop/build/src/build/install-build-deps.py --no-prompt --no-chromeos-fonts --no-arm",
            "desktop/scripts/linux-unit-tests.sh arm64"])

    def test_every_script_the_jobs_run_starts_them(self):
        changes = re.search(r"changes: \[([^\]]*)\]", self.jobs[".linux-desktop"]).group(1)
        patterns = [p.strip() for p in changes.split(",")]
        text = "".join(self.jobs[j] for j in (".linux-desktop", "linux-x64", "linux-arm64", "linux-arm64-tests"))
        for script in sorted(set(re.findall(r"desktop/scripts/[\w-]+\.sh", text))):
            with self.subTest(script=script):
                self.assertIn(script, patterns)
        for path in ("branding/svg/**/*", "desktop/platforms/**/*", "desktop/patches/**/*",
                     "desktop/carried/**/*"):
            self.assertIn(path, patterns)

    def test_script_tests_can_unpack_xz(self):
        # The Linux entry's tests unpack a .tar.xz; GNU tar runs xz for that.
        self.assertRegex(self.jobs["script-tests"], r"apt-get install [^\n]*\bxz-utils\b")

    def test_script_tests_have_patch(self):
        # check_patches.py's tests apply patches with it.
        self.assertRegex(self.jobs["script-tests"], r"apt-get install [^\n]*\bpatch\b")


class BuildHostTest(unittest.TestCase):
    """linux-build-host.sh with stand-ins for root, apt-get and curl: what it asks apt for."""

    def run_host(self, *args):
        tmp = tempfile.mkdtemp(prefix="lb-build-host-")
        self.addCleanup(shutil.rmtree, tmp)
        log = os.path.join(tmp, "apt")
        bin_dir = os.path.join(tmp, "bin")
        write(os.path.join(bin_dir, "id"), "#!/bin/sh\necho 0\n", executable=True)
        write(os.path.join(bin_dir, "uname"), "#!/bin/sh\necho x86_64\n", executable=True)
        write(os.path.join(bin_dir, "apt-get"), f'#!/bin/sh\necho "$*" >> {shlex.quote(log)}\n',
              executable=True)
        # The sccache download fails: the packages, and that it builds sccache, are all this test
        # is after.
        write(os.path.join(bin_dir, "curl"), "#!/bin/sh\nexit 22\n", executable=True)
        write(os.path.join(bin_dir, "cargo"), "#!/bin/sh\nexit 101\n", executable=True)
        env = dict(os.environ, PATH=bin_dir + os.pathsep + os.environ["PATH"])
        result = subprocess.run(["bash", os.path.join(SCRIPTS, "linux-build-host.sh"), *args],
                                capture_output=True, text=True, env=env)
        installs = []
        if os.path.exists(log):
            with open(log) as f:
                installs = [line.split() for line in f if line.startswith("install")]
        return result, installs

    def test_desktop_adds_ninja_and_clang_format(self):
        _, installs = self.run_host("desktop")
        self.assertEqual(len(installs), 1)
        for package in ("ninja-build", "clang-format", "curl", "git", "cargo"):
            self.assertIn(package, installs[0])

    def test_without_an_argument_the_fetch_and_install_build_deps_tools_only(self):
        _, installs = self.run_host()
        self.assertEqual(len(installs), 1)
        for package in ("git", "python3", "sudo", "lsb-release", "cargo"):
            self.assertIn(package, installs[0])
        for package in ("ninja-build", "clang-format"):
            self.assertNotIn(package, installs[0])

    def test_it_builds_our_sccache_after_the_packages(self):
        # Ubuntu's cargo, from the packages, builds sccache with our patches into the PATH.
        result, _ = self.run_host()
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("couldn't download sccache-", result.stderr)
        with open(os.path.join(SCRIPTS, "linux-build-host.sh")) as f:
            self.assertRegex(f.read(), r'(?m)^"\$\(dirname "\$0"\)/\.\./\.\./chromium/scripts/'
                                       r'build-sccache\.sh" /usr/local/bin$')

    def test_anything_else_is_refused_before_it_installs(self):
        result, installs = self.run_host("ios")
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("usage: linux-build-host.sh [desktop]", result.stderr)
        self.assertEqual(installs, [])


class UnitTestsTest(unittest.TestCase):
    """linux-unit-tests.sh on a stand-in tree (LB_SRC) and a Linux host of a stand-in architecture."""

    def setUp(self):
        self.tmp = tempfile.mkdtemp(prefix="lb-linux-unit-")
        self.addCleanup(shutil.rmtree, self.tmp)
        self.src = os.path.join(self.tmp, "src")
        self.bin = os.path.join(self.tmp, "bin")
        self.log = os.path.join(self.tmp, "ran")
        self.machine("x86_64")

    def machine(self, name):
        write(os.path.join(self.bin, "uname"),
              f'#!/bin/sh\n[ "$1" = -m ] && echo {name} || echo Linux\n', executable=True)
        write(os.path.join(self.bin, "sysctl"), "#!/bin/sh\nexit 1\n", executable=True)

    def build(self, out):
        for t in unit_tests_targets():
            write(os.path.join(self.src, out, t),
                  f'#!/bin/sh\necho "{t} $*" >> {shlex.quote(self.log)}\n', executable=True)

    def run_tests(self, *args):
        env = dict(os.environ, LB_SRC=self.src, PATH=self.bin + os.pathsep + os.environ["PATH"])
        return subprocess.run(["bash", os.path.join(SCRIPTS, "linux-unit-tests.sh"), *args],
                              capture_output=True, text=True, env=env)

    def ran(self):
        if not os.path.exists(self.log):
            return []
        with open(self.log) as f:
            return f.read().splitlines()

    def test_x64_runs_its_build(self):
        self.build("out/Default")
        result = self.run_tests()
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(self.ran(), ["lb_unittests ", "lb_core_unittests "])

    def test_arm64_runs_the_build_made_on_x64(self):
        # The arm64 build is cross-compiled on x64 into out/Default-arm64; its tests run on arm64.
        self.machine("aarch64")
        self.build("out/Default-arm64")
        result = self.run_tests()
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(self.ran(), ["lb_unittests ", "lb_core_unittests "])

    def test_another_architectures_tests_are_refused(self):
        self.build("out/Default-arm64")
        result = self.run_tests("arm64")
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("the arm64 tests run on an arm64 machine", result.stderr)
        self.assertEqual(self.ran(), [])

    def test_a_failing_test_fails_it(self):
        self.build("out/Default")
        write(os.path.join(self.src, "out/Default/lb_unittests"), "#!/bin/sh\nexit 3\n", executable=True)
        result = self.run_tests()
        self.assertNotEqual(result.returncode, 0)
        self.assertEqual(self.ran(), [])

    def test_unbuilt_tests_name_the_build_that_makes_them(self):
        result = self.run_tests()
        self.assertNotEqual(result.returncode, 0)
        self.assertIn('LB_EXTRA_TARGETS="lb_unittests lb_core_unittests" desktop/scripts/build.sh x64',
                      result.stderr)

    def test_only_our_architecture_names(self):
        result = self.run_tests("x86_64")
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("Linux builds arm64 x64, not x86_64", result.stderr)


if __name__ == "__main__":
    unittest.main()
