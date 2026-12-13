#!/usr/bin/env python3
# This Source Code Form is subject to the terms of the Mozilla Public
# License, v. 2.0. If a copy of the MPL was not distributed with this
# file, You can obtain one at https://mozilla.org/MPL/2.0/.
"""Tests for junit_failures.py: the output of the lb_junit_tests that didn't pass."""

import os
import shutil
import subprocess
import sys
import tempfile
import unittest

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import junit_failures  # noqa: E402

SCRIPT = os.path.join(os.path.dirname(os.path.abspath(__file__)), "junit_failures.py")


class FailedBlocksTest(unittest.TestCase):
    def test_a_passing_test_shows_nothing(self):
        self.assertEqual(junit_failures.failed_blocks([
            "[ RUN      ] a.T.passes", "noise", "[       OK ] a.T.passes (1 ms)"]), [])

    def test_a_failing_test_shows_its_block(self):
        self.assertEqual(junit_failures.failed_blocks([
            "[ RUN      ] a.T.passes", "noise", "[       OK ] a.T.passes (1 ms)",
            "[ RUN      ] a.T.fails", "trace", "[  FAILED  ] a.T.fails (2 ms)",
            "between tests"]),
            [["[ RUN      ] a.T.fails", "trace", "[  FAILED  ] a.T.fails (2 ms)"]])

    def test_a_test_that_never_finished_shows_its_block(self):
        self.assertEqual(junit_failures.failed_blocks([
            "[ RUN      ] a.T.crashes", "fatal", "[ RUN      ] a.T.passes",
            "[       OK ] a.T.passes (1 ms)", "[ RUN      ] a.T.last", "killed"]),
            [["[ RUN      ] a.T.crashes", "fatal"], ["[ RUN      ] a.T.last", "killed"]])

    def test_the_raw_log_is_the_last_one_named(self):
        self.assertEqual(junit_failures.raw_log("x\nC Main  RAW LOGS: file:///a/raw.txt\n"
                                                "C Main  RAW LOGS: file:///b/raw.txt\n"),
                         "/b/raw.txt")
        self.assertIsNone(junit_failures.raw_log("no raw log here\n"))


class MainTest(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.mkdtemp(prefix="lb-junit-failures-")
        self.addCleanup(shutil.rmtree, self.tmp)

    def run_on(self, runner_output):
        out = os.path.join(self.tmp, "runner.txt")
        with open(out, "w") as f:
            f.write(runner_output)
        return subprocess.run([sys.executable, SCRIPT, out], capture_output=True, text=True)

    def test_a_long_block_is_cut(self):
        raw = os.path.join(self.tmp, "raw.txt")
        with open(raw, "w") as f:
            f.write("[ RUN      ] a.T.fails\n")
            f.write("".join(f"line {i}\n" for i in range(junit_failures.MAX_LINES + 50)))
            f.write("[  FAILED  ] a.T.fails\n")
        result = self.run_on(f"RAW LOGS: file://{raw}\n")
        self.assertEqual(result.returncode, 0, result.stderr)
        lines = result.stdout.splitlines()
        self.assertEqual(len(lines), junit_failures.MAX_LINES + 1)
        self.assertEqual(lines[-1], f"... 52 more lines in {raw}")

    def test_no_raw_log_prints_nothing(self):
        result = self.run_on("the runner stopped before any test\n")
        self.assertEqual((result.returncode, result.stdout), (0, ""))

    def test_a_missing_raw_log_is_said_but_does_not_fail(self):
        result = self.run_on(f"RAW LOGS: file://{self.tmp}/gone.txt\n")
        self.assertEqual(result.returncode, 0)
        self.assertIn("gone.txt", result.stderr)


if __name__ == "__main__":
    unittest.main()
