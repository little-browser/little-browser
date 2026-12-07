# This Source Code Form is subject to the terms of the Mozilla Public
# License, v. 2.0. If a copy of the MPL was not distributed with this
# file, You can obtain one at https://mozilla.org/MPL/2.0/.

"""deploy.sh, against a stand-in `aws` that records its calls."""

import os
import shutil
import subprocess
import tempfile
import unittest

HERE = os.path.dirname(os.path.abspath(__file__))

# Answers update-function-code with a version (per function), logs every call.
FAKE_AWS = """#!/bin/sh
echo "$*" >> "$AWS_LOG"
case "$*" in
  *"update-function-code"*"--function-name lb-cleanup"*) echo 3 ;;
  *"update-function-code"*) echo 7 ;;
  *"wait published-version-active"*) [ -z "${AWS_FAIL_WAIT:-}" ] || exit 255 ;;
esac
"""

ENV = {
    "LB_SYNC_DEV_REGION": "eu-west-1",
    "LB_SYNC_DEV_STORE_FUNCTION": "lb-store",
    "LB_SYNC_DEV_CLEANUP_FUNCTION": "lb-cleanup",
}


class DeployTest(unittest.TestCase):
    def setUp(self):
        self.dir = tempfile.mkdtemp()
        self.addCleanup(shutil.rmtree, self.dir)
        # The script runs from its own folder's parent, where the zips are.
        os.makedirs(os.path.join(self.dir, "scripts"))
        shutil.copy(os.path.join(HERE, "deploy.sh"), os.path.join(self.dir, "scripts"))
        for function in ("store", "cleanup"):
            folder = os.path.join(self.dir, "target", "lambda", function)
            os.makedirs(folder)
            open(os.path.join(folder, "bootstrap.zip"), "w").close()
        bin_dir = os.path.join(self.dir, "bin")
        os.makedirs(bin_dir)
        with open(os.path.join(bin_dir, "aws"), "w") as f:
            f.write(FAKE_AWS)
        os.chmod(os.path.join(bin_dir, "aws"), 0o755)
        self.log = os.path.join(self.dir, "aws.log")
        self.env = {"PATH": f"{bin_dir}:{os.environ['PATH']}", "AWS_LOG": self.log}

    def deploy(self, *args, **env):
        return subprocess.run(["sh", os.path.join(self.dir, "scripts", "deploy.sh"), *args],
                              env={**self.env, **env}, capture_output=True, text=True)

    def calls(self):
        if not os.path.exists(self.log):
            return []
        with open(self.log) as f:
            return f.read().splitlines()

    def test_deploys_cleanup_then_store_and_points_the_alias(self):
        result = self.deploy("dev", **ENV)
        self.assertEqual(result.returncode, 0, result.stderr)
        calls = self.calls()
        self.assertEqual(len(calls), 6, calls)
        self.assertIn("update-function-code --function-name lb-cleanup", calls[0])
        self.assertIn("fileb://target/lambda/cleanup/bootstrap.zip --publish", calls[0])
        self.assertIn("--region eu-west-1", calls[0])
        self.assertIn("wait published-version-active --function-name lb-cleanup "
                      "--qualifier 3", calls[1])
        self.assertIn("update-alias --function-name lb-cleanup --name live "
                      "--function-version 3", calls[2])
        self.assertIn("update-function-code --function-name lb-store", calls[3])
        self.assertIn("fileb://target/lambda/store/bootstrap.zip", calls[3])
        self.assertIn("--function-version 7", calls[5])
        self.assertIn("lb-store is now version 7", result.stdout)

    def test_prod_takes_its_own_variables(self):
        result = self.deploy("prod", LB_SYNC_PROD_REGION="us-east-1",
                             LB_SYNC_PROD_STORE_FUNCTION="p-store",
                             LB_SYNC_PROD_CLEANUP_FUNCTION="p-cleanup", **ENV)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertTrue(all("--region us-east-1" in call for call in self.calls()))
        self.assertIn("--function-name p-cleanup", self.calls()[0])

    def test_usage(self):
        for args in ((), ("staging",)):
            result = self.deploy(*args, **ENV)
            self.assertEqual(result.returncode, 2)
            self.assertIn("usage", result.stderr)
        self.assertEqual(self.calls(), [])

    def test_a_missing_variable_deploys_nothing(self):
        env = dict(ENV)
        del env["LB_SYNC_DEV_CLEANUP_FUNCTION"]
        self.assertNotEqual(self.deploy("dev", **env).returncode, 0)
        self.assertEqual(self.calls(), [])

    def test_a_missing_zip_deploys_nothing(self):
        os.remove(os.path.join(self.dir, "target", "lambda", "cleanup", "bootstrap.zip"))
        result = self.deploy("dev", **ENV)
        self.assertEqual(result.returncode, 1)
        self.assertIn("bootstrap.zip is missing", result.stderr)
        self.assertEqual(self.calls(), [])

    def test_a_version_that_never_becomes_active_moves_no_alias(self):
        result = self.deploy("dev", AWS_FAIL_WAIT="1", **ENV)
        self.assertNotEqual(result.returncode, 0)
        self.assertFalse(any("update-alias" in call for call in self.calls()))


if __name__ == "__main__":
    unittest.main()
