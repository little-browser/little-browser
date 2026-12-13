# This Source Code Form is subject to the terms of the Mozilla Public
# License, v. 2.0. If a copy of the MPL was not distributed with this
# file, You can obtain one at https://mozilla.org/MPL/2.0/.
"""Tests for fdroid-repo.sh, with stand-ins for aws (a folder as the bucket), keytool (the key's
certificate) and fdroid (an index listing the repository's APKs by version code): what goes into
the repository, what leaves it, and what stops a run."""

import base64
import json
import os
import shutil
import stat
import subprocess
import tempfile
import unittest

ANDROID = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
REPO = os.path.dirname(ANDROID)
PACKAGE = "app.littlebrowser.browser"
PIN = "ab" * 32

AWS = """#!/usr/bin/env bash
echo "aws $*" >> "$STUB/log"
args=("$@")
case "$1 $2" in
  "s3 sync")
    src="${args[3]}" dst="${args[4]}"
    if [[ "$src" == s3://* ]]; then cp "$STUB/bucket/fdroid/repo/"*.apk "$dst" 2>/dev/null || true
    else
      [ ! -e "$STUB/index-sync-fails" ] || exit 1
      excludes=() i=5
      while [ $i -lt ${#args[@]} ]; do
        [ "${args[$i]}" != --exclude ] || excludes+=("${args[$((i + 1))]}")
        i=$((i + 1))
      done
      (cd "$src" && find . -type f) | while IFS= read -r f; do
        f="${f#./}"
        for pattern in "${excludes[@]}"; do [[ "$f" != $pattern ]] || continue 2; done
        mkdir -p "$(dirname "$STUB/bucket/fdroid/repo/$f")" && cp "$src$f" "$STUB/bucket/fdroid/repo/$f"
      done
    fi ;;
  "s3 cp")
    src="${args[3]}" dst="${args[4]}"
    if [[ "$src" == s3://* ]]; then cp "$STUB/bucket/${src#s3://bucket/}" "$dst"
    else mkdir -p "$(dirname "$STUB/bucket/${dst#s3://bucket/}")" && cp "$src" "$STUB/bucket/${dst#s3://bucket/}"; fi ;;
  "s3api head-object") [ -f "$STUB/bucket/${args[5]}" ] ;;
  "s3 rm") [ ! -e "$STUB/rm-fails" ] || exit 1; rm "$STUB/bucket/${args[3]#s3://bucket/}" ;;
  "cloudfront create-invalidation") echo I1 ;;
  "cloudfront wait") ;;
  *) echo "unexpected aws $*" >&2; exit 9 ;;
esac
"""

KEYTOOL = """#!/bin/sh
[ -n "$KEY_PASS" ] || { echo "no password in the environment" >&2; exit 1; }
echo "Alias name: fdroid-repo"
echo "	 SHA256: $(cat "$STUB/cert")"
"""

# Writes the three index files, index-v2.json listing every APK in repo/ by the version code in
# its name, and logs the settings and metadata it was given. Like fdroidserver, it copies
# repo_icon, read from the folder it runs in, to repo/icons/, or writes a placeholder there.
FDROID = """#!/usr/bin/env python3
import json, os, re, shutil, sys
stub = os.environ["STUB"]
with open(os.path.join(stub, "log"), "a") as log:
    log.write("fdroid " + " ".join(sys.argv[1:]) + "\\n")
with open("config.yml") as f:
    config = f.read()
assert "{env: KEY_PASS}" in config and os.environ["KEY_PASS"] not in config
assert os.path.exists("metadata/app.littlebrowser.browser.yml")
assert os.path.exists("metadata/app.littlebrowser.browser/en-US/full_description.txt")
icon = re.search(r"^repo_icon: (.*)$", config, re.M).group(1)
os.makedirs("repo/icons", exist_ok=True)
if os.path.exists(icon):
    shutil.copyfile(icon, os.path.join("repo/icons", os.path.basename(icon)))
else:
    with open(os.path.join("repo/icons", os.path.basename(icon)), "w") as f:
        f.write("placeholder")
assert os.path.exists("metadata/app.littlebrowser.browser/en-US/images/featureGraphic.png")
with open(os.path.join(stub, "config.yml"), "w") as f:
    f.write(config)
# When each APK was added: from the index it wrote before, with today for new ones.
added = {}
if os.path.exists("repo/index-v2.json"):
    with open("repo/index-v2.json") as f:
        for v in json.load(f)["packages"]["app.littlebrowser.browser"]["versions"].values():
            added[v["file"]["name"]] = v["added"]
versions = {}
for n in sorted(os.listdir("repo")):
    m = re.fullmatch(r"app\\.littlebrowser\\.browser_(\\d+)\\.apk", n)
    if m:
        versions[n] = {"file": {"name": "/" + n}, "manifest": {"versionCode": int(m.group(1))},
                       "added": added.get("/" + n, int(os.environ.get("STUB_TODAY", "1796601600000")))}
with open("repo/index-v2.json", "w") as f:
    json.dump({"packages": {"app.littlebrowser.browser": {"versions": versions}}}, f)
for n in ("index-v1.jar", "entry.jar"):
    open(os.path.join("repo", n), "w").close()
# Its run report, which stays off the bucket.
os.makedirs("repo/status", exist_ok=True)
with open("repo/status/update.json", "w") as f:
    f.write("{}")
"""


def executable(path, text):
    with open(path, "w") as f:
        f.write(text)
    os.chmod(path, os.stat(path).st_mode | stat.S_IEXEC)


@unittest.skipUnless(shutil.which("jq"), "needs jq")
class FdroidRepoTest(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.mkdtemp(prefix="lb-fdroid-")
        self.addCleanup(shutil.rmtree, self.tmp)
        root = self.root = os.path.join(self.tmp, "repo")
        for rel in ("android/scripts/fdroid-repo.sh", "android/scripts/keys.sh",
                    "android/scripts/version_code.py",
                    "chromium/scripts/lib.sh", "branding/exports/android/play-store-512.png",
                    "branding/exports/android/play-feature-graphic.png"):
            os.makedirs(os.path.dirname(os.path.join(root, rel)), exist_ok=True)
            shutil.copy2(os.path.join(REPO, rel), os.path.join(root, rel))
        shutil.copytree(os.path.join(ANDROID, "listing"), os.path.join(root, "android/listing"))
        with open(os.path.join(root, "chromium/VERSIONS"), "w") as f:
            f.write("CHROMIUM_VERSION=158.0.8127.107\n")
        os.makedirs(os.path.join(root, "android/signing"))
        with open(os.path.join(root, "android/signing/fdroid-repo-certificate.sha256"), "w") as f:
            f.write(PIN + "\n")
        self.stub = os.path.join(self.tmp, "stub")
        self.bucket = os.path.join(self.stub, "bucket/fdroid/repo")
        os.makedirs(self.bucket)
        os.makedirs(os.path.join(self.stub, "bin"))
        executable(os.path.join(self.stub, "bin/aws"), AWS)
        executable(os.path.join(self.stub, "bin/keytool"), KEYTOOL)
        executable(os.path.join(self.stub, "bin/fdroid"), FDROID)
        with open(os.path.join(self.stub, "cert"), "w") as f:
            f.write(":".join(PIN[i:i + 2].upper() for i in range(0, 64, 2)))
        self.keys = os.path.join(self.tmp, "keys")
        os.makedirs(self.keys)
        with open(os.path.join(self.keys, "fdroid-repo.json"), "w") as f:
            json.dump({"keystore_base64": base64.b64encode(b"p12").decode(),
                       "alias": "fdroid-repo", "password": "s3cret-pass"}, f)

    def in_bucket(self, *codes):
        for code in codes:
            with open(os.path.join(self.bucket, f"{PACKAGE}_{code}.apk"), "w") as f:
                f.write(f"apk {code}")

    def bucket_apks(self):
        return sorted(int(n[len(PACKAGE) + 1:-4]) for n in os.listdir(self.bucket)
                      if n.endswith(".apk"))

    def publish(self, version="158.0.8127.107-3", cpu="arm64", name=None, **env):
        apk = os.path.join(self.tmp, name or f"LittleBrowser-android-{cpu}.apk")
        with open(apk, "w") as f:
            f.write("new apk")
        run_env = dict(os.environ, PATH=f"{self.stub}/bin:{os.environ['PATH']}", STUB=self.stub,
                       LB_SIGNING_KEYS_DIR=self.keys, LB_DOWNLOADS_BUCKET="bucket",
                       LB_DOWNLOADS_DISTRIBUTION="dist",
                       LB_DOWNLOADS_URL="https://downloads.invalid")
        run_env.pop("LB_DRY_RUN", None)
        run_env.update(env)
        return subprocess.run(["bash", os.path.join(self.root, "android/scripts/fdroid-repo.sh"),
                               version, apk], env=run_env, capture_output=True, text=True)

    def log(self):
        with open(os.path.join(self.stub, "log")) as f:
            return f.read().splitlines()

    def test_the_first_release(self):
        result = self.publish()
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(self.bucket_apks(), [812710724])
        for f in ("index-v1.jar", "index-v2.json", "entry.jar"):
            self.assertTrue(os.path.exists(os.path.join(self.bucket, f)), f)
        with open(os.path.join(self.bucket, "icons/icon.png"), "rb") as f, \
                open(os.path.join(REPO, "branding/exports/android/play-store-512.png"), "rb") as brand:
            self.assertEqual(f.read(), brand.read())  # the brand's icon, not fdroidserver's placeholder
        with open(os.path.join(self.stub, "config.yml")) as f:
            config = f.read()
        self.assertIn("repo_url: https://downloads.invalid/fdroid/repo\n", config)
        self.assertIn("repo_keyalias: fdroid-repo\n", config)
        self.assertNotIn("s3cret-pass", config + result.stdout + result.stderr)
        self.assertIn("fdroid update --pretty", self.log())
        self.assertIn(f"published https://downloads.invalid/fdroid/repo", result.stdout)

    def test_each_apk_keeps_the_date_it_was_first_added(self):
        self.assertEqual(self.publish(version="158.0.8127.107-2", STUB_TODAY="1796083200000").returncode, 0)
        result = self.publish(cpu="x64", STUB_TODAY="1796601600000")
        self.assertEqual(result.returncode, 0, result.stderr)
        with open(os.path.join(self.bucket, "index-v2.json")) as f:
            versions = json.load(f)["packages"][PACKAGE]["versions"]
        self.assertEqual({n: v["added"] for n, v in versions.items()},
                         {f"{PACKAGE}_812710714.apk": 1796083200000,
                          f"{PACKAGE}_812710729.apk": 1796601600000})

    def test_fdroidservers_run_reports_stay_off_the_bucket(self):
        result = self.publish()
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertFalse(os.path.exists(os.path.join(self.bucket, "status")))
        dry = self.publish(LB_DRY_RUN="1")
        self.assertNotIn("status/", dry.stdout)

    def test_keeps_the_newest_two_of_each_cpu(self):
        # arm64's -1 and -2 and x64's -2 are there; -3's arm64 build leaves -1's out.
        self.in_bucket(812710704, 812710714, 812710719)
        result = self.publish()
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(self.bucket_apks(), [812710714, 812710719, 812710724])
        self.assertIn(f"{PACKAGE}_812710704.apk removed", result.stdout)
        log = self.log()
        rm = [i for i, line in enumerate(log) if line.startswith("aws s3 rm")]
        index = [i for i, line in enumerate(log) if line.startswith("aws s3 sync") and "--exclude *.apk" in line]
        served = [i for i, line in enumerate(log) if line.startswith("aws cloudfront wait")]
        self.assertEqual(len(rm), 1)
        # The new index first, served, then the APK it no longer lists goes.
        self.assertLess(index[0], served[0])
        self.assertLess(served[0], rm[0])

    def test_an_apk_that_cant_be_deleted_warns(self):
        self.in_bucket(812710704, 812710714)
        open(os.path.join(self.stub, "rm-fails"), "w").close()
        result = self.publish()
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn(f"couldn't delete fdroid/repo/{PACKAGE}_812710704.apk", result.stderr)
        self.assertIn("published https://downloads.invalid/fdroid/repo", result.stdout)

    def test_another_apk_with_the_same_version_code_stops(self):
        self.in_bucket(812710724)
        result = self.publish()
        self.assertNotEqual(result.returncode, 0)
        self.assertIn(f"{PACKAGE}_812710724.apk is already in the F-Droid repository as another file",
                      result.stderr)
        self.assertNotIn("fdroid update --pretty", self.log())

    def test_a_run_after_a_failed_index_upload_finishes_the_job(self):
        # The first run uploads the APK, then fails to upload the indexes listing it.
        open(os.path.join(self.stub, "index-sync-fails"), "w").close()
        self.assertNotEqual(self.publish().returncode, 0)
        self.assertEqual(self.bucket_apks(), [812710724])
        self.assertFalse(os.path.exists(os.path.join(self.bucket, "index-v2.json")))
        os.remove(os.path.join(self.stub, "index-sync-fails"))
        result = self.publish()
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn("already in the F-Droid repository: writing its indexes again", result.stdout)
        with open(os.path.join(self.bucket, "index-v2.json")) as f:
            versions = json.load(f)["packages"][PACKAGE]["versions"]
        self.assertEqual([v["manifest"]["versionCode"] for v in versions.values()], [812710724])

    def test_an_older_release_than_the_repositorys_stops(self):
        self.in_bucket(812710724, 812710734)
        result = self.publish(version="158.0.8127.107-1")
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("older than the F-Droid repository's newest 2 for arm64", result.stderr)
        self.assertEqual(self.bucket_apks(), [812710724, 812710734])

    def test_another_key_stops(self):
        with open(os.path.join(self.stub, "cert"), "w") as f:
            f.write("CD" * 32)
        result = self.publish()
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("not android/signing/fdroid-repo-certificate.sha256's", result.stderr)
        self.assertEqual(self.bucket_apks(), [])

    def test_no_key_stops(self):
        os.remove(os.path.join(self.keys, "fdroid-repo.json"))
        result = self.publish()
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("little-browser/signing/fdroid-repo has no key yet", result.stderr)

    def test_other_files_are_refused(self):
        for name in ("LittleBrowser-macos-arm64.dmg", "LittleBrowser-android-arm.apk", "ChromePublic.apk"):
            result = self.publish(name=name)
            self.assertNotEqual(result.returncode, 0, name)
            self.assertIn("is not LittleBrowser-android-<arm64 or x64>.apk", result.stderr, name)

    def test_not_a_release(self):
        for version in ("158.0.8127.107", "158.0.8127.107-11", "158.0.8127.88-1"):
            result = self.publish(version=version)
            self.assertNotEqual(result.returncode, 0, version)
            self.assertIn(f"release {version} is not", result.stderr, version)

    def test_a_dry_run_uploads_nothing(self):
        self.in_bucket(812710714)
        result = self.publish(LB_DRY_RUN="1")
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn(f"./{PACKAGE}_812710724.apk", result.stdout)
        self.assertEqual(self.bucket_apks(), [812710714])
        self.assertFalse([line for line in self.log() if line.startswith(("aws s3 cp", "aws s3 rm", "aws cloudfront"))])


if __name__ == "__main__":
    unittest.main()
