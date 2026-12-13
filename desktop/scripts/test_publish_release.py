# This Source Code Form is subject to the terms of the Mozilla Public
# License, v. 2.0. If a copy of the MPL was not distributed with this
# file, You can obtain one at https://mozilla.org/MPL/2.0/.
"""Tests for publish-release.sh, run as a dry run against a stand-in `aws` (no uploads):
python3 -I -m unittest discover -s desktop/scripts. Needs bash, jq and git. Its version check
takes the release form the builds and CI's release rules take (release_revision in
chromium/scripts/lib.sh), before anything is uploaded."""

import json
import os
import re
import shutil
import stat
import subprocess
import tempfile
import unittest

SCRIPTS = os.path.dirname(os.path.abspath(__file__))
REPO = os.path.dirname(os.path.dirname(SCRIPTS))
PUBLISH = os.path.join(SCRIPTS, "publish-release.sh")
with open(os.path.join(REPO, "chromium", "VERSIONS")) as _f:
    CHROMIUM = re.search(r"^CHROMIUM_VERSION=(\S+)", _f.read(), re.M).group(1)
HOST = "https://downloads.invalid"

# Answers the two reads a dry run makes: is a file already uploaded (with the SHA-256 it was
# uploaded with: the stand-in file's text), and the current releases.json. Everything else fails,
# so a dry run that tried to upload would show it.
AWS = """#!/bin/sh
case "$1 $2" in
  "s3api head-object") key="$(echo "$@" | sed 's/.*--key \\([^ ]*\\).*/\\1/')"
    [ -f "$STUB/published/$key" ] && cat "$STUB/published/$key" ;;
  "s3 cp") [ -f "$STUB/releases.json" ] && cp "$STUB/releases.json" "$5" ;;
  *) echo "unexpected aws $*" >&2; exit 9 ;;
esac
"""


def version(revision):
    return "%s-%d" % (CHROMIUM, revision)


def entry(revision, arches=("arm64",), chromium=CHROMIUM, security=False, platform="macos"):
    v = version(revision)
    ext = "dmg" if platform == "macos" else "apk"
    return {"version": v, "date": "2026-11-20", "channel": "beta", "chromium": chromium,
            "security": security, "notes": ["Notes of %s." % v],
            "files": [{"platform": platform, "arch": a,
                       "url": "%s/%s/LittleBrowser-%s-%s-%s.%s" % (HOST, v, v, platform, a, ext),
                       "size": 1, "sha256": "ab"} for a in arches]}

# The SHA-256 of the stand-in disk image publish() writes ("disk image").
DISK_IMAGE_SHA256 = "0bb2f0f3ed953c47d835a7adaefd95afa328e30a5c80fdce417dd12b014ad602"


@unittest.skipUnless(shutil.which("jq") and shutil.which("git"), "needs jq and git")
class PublishReleaseTest(unittest.TestCase):
    def setUp(self):
        self.dir = tempfile.mkdtemp(prefix="lb-publish-")
        self.addCleanup(shutil.rmtree, self.dir)
        os.makedirs(os.path.join(self.dir, "bin"))
        os.makedirs(os.path.join(self.dir, "published"))
        aws = os.path.join(self.dir, "bin", "aws")
        with open(aws, "w") as f:
            f.write(AWS)
        os.chmod(aws, os.stat(aws).st_mode | stat.S_IXUSR)

    def listed(self, *releases):
        with open(os.path.join(self.dir, "releases.json"), "w") as f:
            json.dump({"releases": list(releases)}, f)

    def publish(self, revision, arch, name=None, check=True, **env):
        dmg = os.path.join(self.dir, name or "LittleBrowser-macos-%s.dmg" % arch)
        with open(dmg, "w") as f:
            f.write("disk image")
        run_env = dict(os.environ, PATH="%s/bin:%s" % (self.dir, os.environ["PATH"]),
                       STUB=self.dir, LB_DRY_RUN="1", LB_DOWNLOADS_BUCKET="bucket",
                       LB_DOWNLOADS_DISTRIBUTION="dist", LB_DOWNLOADS_URL=HOST,
                       LB_RELEASE_NOTES="A note.")
        for k in ("LB_SECURITY_RELEASE",):
            run_env.pop(k, None)
        run_env.update(env)
        result = subprocess.run(["bash", PUBLISH, version(revision), dmg], env=run_env,
                                capture_output=True, text=True)
        if check:
            self.assertEqual(result.returncode, 0, result.stderr)
        return result

    def releases(self, result):
        text = result.stdout.split("dry run: this releases.json:\n", 1)[1]
        return json.loads(text.split("dry run: GitLab's release would then read:", 1)[0])

    def test_the_architecture_comes_from_the_file_name(self):
        result = self.publish(1, "x64")
        files = self.releases(result)["releases"][0]["files"]
        self.assertEqual([(f["platform"], f["arch"]) for f in files], [("macos", "x64")])
        self.assertTrue(files[0]["url"].endswith("/LittleBrowser-%s-macos-x64.dmg" % version(1)))
        self.assertIn("dry run: this updates/macos-x64.xml:", result.stdout)
        self.assertIn("s3://bucket/%s/LittleBrowser-%s-macos-x64.dmg" % (version(1), version(1)),
                      result.stdout)

    def test_an_android_apk(self):
        self.listed(entry(1))
        result = self.publish(1, "arm64", name="LittleBrowser-android-arm64.apk", LB_RELEASE_NOTES="")
        release = self.releases(result)["releases"][0]
        apk = release["files"][1]
        self.assertEqual((apk["platform"], apk["arch"]), ("android", "arm64"))
        self.assertTrue(apk["url"].endswith("/%s/LittleBrowser-%s-android-arm64.apk" % (version(1), version(1))))
        self.assertNotIn("update", apk)  # Android's updates come from Play and F-Droid
        self.assertEqual(release["notes"], ["Notes of %s." % version(1)])
        self.assertNotIn("updates/", result.stdout)
        self.assertNotIn("warning", result.stderr)

    def test_an_apk_uploads_once_with_its_type(self):
        log = os.path.join(self.dir, "aws.log")
        aws = os.path.join(self.dir, "bin", "aws")
        with open(aws, "w") as f:   # a real run: every call logged, uploads accepted
            f.write("""#!/bin/sh
echo "$*" >> %s
case "$1 $2" in
  "s3api head-object") exit 1 ;;
  "s3 cp") [ "$4" != s3://bucket/releases.json ] || exit 1 ;;   # no releases.json yet
  "cloudfront create-invalidation") echo I1 ;;
esac
""" % log)
        result = self.publish(1, "x64", name="LittleBrowser-android-x64.apk", LB_DRY_RUN="0")
        with open(log) as f:
            calls = f.read().splitlines()
        uploads = [c for c in calls if c.startswith("s3 cp") and ".apk " in c]
        key = "%s/LittleBrowser-%s-android-x64.apk" % (version(1), version(1))
        self.assertEqual(len(uploads), 1, calls)
        self.assertIn("s3://bucket/" + key, uploads[0])
        self.assertIn("--content-type application/vnd.android.package-archive", uploads[0])
        self.assertIn("--metadata sha256=", uploads[0])
        invalidation = [c for c in calls if c.startswith("cloudfront create-invalidation")]
        self.assertIn("--paths /releases.json --query", invalidation[0])
        self.assertIn("published %s/%s" % (HOST, key), result.stdout)

    def test_other_file_names_are_refused(self):
        for name in ("LittleBrowser-macos-x86_64.dmg", "LittleBrowser.dmg",
                     "LittleBrowser-android-arm64.dmg", "LittleBrowser-macos-arm64.apk",
                     "LittleBrowser-android-arm.apk", "ChromePublic.apk"):
            with self.subTest(name=name):
                result = self.publish(1, "x64", name=name, check=False)
                self.assertNotEqual(result.returncode, 0)
                self.assertIn("is not LittleBrowser-macos-<arm64 or x64>.dmg", result.stderr)

    def test_a_published_build_is_never_replaced(self):
        v = version(1)
        os.makedirs(os.path.join(self.dir, "published", v))
        open(os.path.join(self.dir, "published", v, "LittleBrowser-%s-macos-x64.dmg" % v), "w").close()
        result = self.publish(1, "x64", check=False)
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("is already published", result.stderr)

    def test_a_listed_build_is_never_replaced(self):
        self.listed(entry(1, arches=("x64",)))
        result = self.publish(1, "x64", check=False, LB_RELEASE_NOTES="")
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("is already published", result.stderr)

    def test_an_uploaded_build_that_isnt_listed_yet_is_listed(self):
        # A run that failed between uploading the file and releases.json, run again.
        v = version(1)
        os.makedirs(os.path.join(self.dir, "published", v))
        with open(os.path.join(self.dir, "published", v, "LittleBrowser-%s-macos-x64.dmg" % v), "w") as f:
            f.write(DISK_IMAGE_SHA256 + "\n")
        result = self.publish(1, "x64")
        self.assertIn("uploaded, the same file, but not listed: listing it", result.stdout)
        files = self.releases(result)["releases"][0]["files"]
        self.assertEqual([(f["arch"], f["sha256"]) for f in files], [("x64", DISK_IMAGE_SHA256)])

    def test_the_security_default_counts_from_the_platforms_release_before(self):
        # -2 brought this Chromium to Android only: -3 brings it to macOS.
        self.listed(entry(2, platform="android"), entry(1, chromium="1.0.0.1"))
        result = self.publish(3, "arm64")
        release = next(r for r in self.releases(result)["releases"] if r["version"] == version(3))
        self.assertTrue(release["security"])
        self.assertIn("security release: true", result.stdout)

    def test_a_later_build_joins_its_release(self):
        self.listed(entry(1, security=True))
        result = self.publish(1, "x64", LB_RELEASE_NOTES="")
        release = self.releases(result)["releases"][0]
        self.assertEqual([f["arch"] for f in release["files"]], ["arm64", "x64"])
        self.assertEqual(release["notes"], ["Notes of %s." % version(1)])
        self.assertTrue(release["security"])
        self.assertIn("security release: true", result.stdout)

    def test_a_later_build_refuses_overrides_it_cannot_apply(self):
        self.listed(entry(1))
        for env in ({"LB_SECURITY_RELEASE": "1", "LB_RELEASE_NOTES": ""}, {"LB_RELEASE_NOTES": "Reworded."}):
            with self.subTest(env=env):
                result = self.publish(1, "x64", check=False, **env)
                self.assertNotEqual(result.returncode, 0)
                self.assertIn("is already out for another build", result.stderr)

    def test_a_release_goes_in_version_order(self):
        # Apple silicon's -6 and -10 are out; Intel's -5 and then -9 arrive later.
        self.listed(entry(10), entry(6), entry(4))
        result = self.publish(9, "x64")
        self.assertEqual([r["version"] for r in self.releases(result)["releases"]],
                         [version(10), version(9), version(6), version(4)])

    def test_notes_and_security_count_from_the_release_before_by_version(self):
        # -4 is on an older Chromium, -6 on this one: -5's previous release is -4, so it is a
        # Chromium update with its security fixes, even though -6 is listed first.
        self.listed(entry(6), entry(4, chromium="1.0.0.1"))
        result = self.publish(5, "x64")
        release = next(r for r in self.releases(result)["releases"] if r["version"] == version(5))
        self.assertTrue(release["security"])
        self.assertEqual(release["notes"][0], "Based on Chromium %s, with its security fixes." % CHROMIUM)



# Where publish-release.sh stops once the version is accepted: the disk image doesn't exist.
PAST_THE_CHECK = "no such file: missing.dmg"


class VersionTest(unittest.TestCase):
    """A repository with publish-release.sh, lib.sh and VERSIONS where they live."""

    def setUp(self):
        self.repo = tempfile.mkdtemp(prefix="lb-publish-release-")
        self.addCleanup(shutil.rmtree, self.repo)
        for rel in ("desktop/scripts/publish-release.sh", "chromium/scripts/lib.sh"):
            os.makedirs(os.path.dirname(os.path.join(self.repo, rel)), exist_ok=True)
            shutil.copy2(os.path.join(REPO, rel), os.path.join(self.repo, rel))
        with open(os.path.join(self.repo, "chromium/VERSIONS"), "w") as f:
            f.write("CHROMIUM_VERSION=1.2.3.4\n")

    def publish(self, version):
        env = {k: v for k, v in os.environ.items() if k != "CI"}
        env.update(LB_DOWNLOADS_BUCKET="b", LB_DOWNLOADS_DISTRIBUTION="d",
                   LB_DOWNLOADS_URL="https://downloads.invalid", LB_DRY_RUN="1")
        return subprocess.run(
            ["bash", os.path.join(self.repo, "desktop/scripts/publish-release.sh"), version,
             "missing.dmg"], capture_output=True, text=True, env=env, cwd=self.repo)

    def test_a_release(self):
        for version in ("1.2.3.4-1", "1.2.3.4-10"):
            self.assertIn(PAST_THE_CHECK, self.publish(version).stderr, version)

    def test_not_a_release(self):
        for version in ("1.2.3.4", "1.2.3.4-0", "1.2.3.4-01", "1.2.3.4-11", "1.2.3.4-10000", "v1.2.3.4-1"):
            result = self.publish(version)
            self.assertNotEqual(result.returncode, 0, version)
            self.assertIn("is not <Chromium version>-<revision>", result.stderr, version)
            self.assertNotIn(PAST_THE_CHECK, result.stderr, version)

    def test_a_release_on_another_chromium_version(self):
        result = self.publish("1.2.3.5-1")
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("not on this tree's Chromium version, 1.2.3.4", result.stderr)



if __name__ == "__main__":
    unittest.main()
