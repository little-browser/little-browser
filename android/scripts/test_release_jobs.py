# This Source Code Form is subject to the terms of the Mozilla Public
# License, v. 2.0. If a copy of the MPL was not distributed with this
# file, You can obtain one at https://mozilla.org/MPL/2.0/.
"""Tests for the Android release jobs' scripts, fetch-secrets.sh, package-android.sh,
publish-android.sh and play-android.sh, with the scripts they run (sign.sh, play.py, publish-release.sh,
fdroid-repo.sh) and aws replaced by stand-ins that log what they were asked; the bucket is the
stand-in folder's s3/."""

import json
import os
import shutil
import subprocess
import sys
import tempfile
import unittest
import zipfile

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from testing import executable  # noqa: E402
import bundle_crash_files  # noqa: E402

ANDROID = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
REPO = os.path.dirname(ANDROID)
RELEASE = "158.0.8127.107-3"
LOGGER = '#!/bin/sh\necho "$(basename "$0") $*" >> "$STUB/log"\n'
# It takes only the arguments the real play.py does.
PLAY = """import os, shutil, sys
sys.path.insert(0, os.environ["REAL_SCRIPTS"])
import play
play.parse(sys.argv[1:])
stub = os.environ["STUB"]
with open(os.path.join(stub, "log"), "a") as f:
    f.write("play.py %s account=%s\\n" % (" ".join(sys.argv[1:]), os.environ.get("LB_PLAY_SERVICE_ACCOUNT_FILE")))
if "--notes" in sys.argv:
    shutil.copy(sys.argv[sys.argv.index("--notes") + 1], os.path.join(stub, "notes"))
fails = [os.path.join(stub, f) for f in ("play-fails", sys.argv[1] + "-fails")]
sys.exit(1 if any(map(os.path.exists, fails)) else 0)
"""


class Jobs(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.mkdtemp(prefix="lb-android-jobs-")
        self.addCleanup(shutil.rmtree, self.tmp)
        root = self.root = os.path.join(self.tmp, "repo")
        for rel in ("android/scripts/fetch-secrets.sh", "android/scripts/package-android.sh",
                    "android/scripts/publish-android.sh", "android/scripts/play-android.sh",
                    "android/scripts/version_code.py", "android/scripts/bundle_crash_files.py",
                    "chromium/scripts/lib.sh"):
            os.makedirs(os.path.dirname(os.path.join(root, rel)), exist_ok=True)
            shutil.copy2(os.path.join(REPO, rel), os.path.join(root, rel))
        self.stub = os.path.join(self.tmp, "stub")
        os.makedirs(self.stub)
        # The scripts they run: each logs its arguments, and play.py the service account too.
        executable(os.path.join(root, "android/scripts/sign.sh"), LOGGER)
        executable(os.path.join(root, "android/scripts/fdroid-repo.sh"), LOGGER)
        executable(os.path.join(root, "desktop/scripts/publish-release.sh"), LOGGER +
                   '[ "$LB_DRY_RUN" = 1 ] || cp "$STUB/after.json" "$STUB/s3/releases.json"\n')
        executable(os.path.join(root, "android/scripts/play.py"), PLAY)
        os.makedirs(os.path.join(self.stub, "bin"))
        os.makedirs(os.path.join(self.stub, "s3"))
        executable(os.path.join(self.stub, "bin/aws"),
                   '#!/bin/sh\necho "aws $*" >> "$STUB/log"\n'
                   'case "$*" in\n'
                   '  "s3api head-object --bucket bucket --key "*) [ -f "$STUB/s3/$6" ] ;;\n'
                   '  "s3 cp --only-show-errors s3://bucket/"*) cp "$STUB/s3/${4#s3://bucket/}" "$5" ;;\n'
                   '  "--region r secretsmanager get-secret-value --secret-id "*)\n'
                   '    eval "id=\\$6"; f="$STUB/secrets/$(echo "$id" | tr / _)"\n'
                   '    if [ -f "$f" ]; then cat "$f"; else echo "ResourceNotFoundException" >&2; exit 254; fi ;;\n'
                   'esac\n')
        self.keys = os.path.join(self.tmp, "keys")
        self.apk_dir = os.path.join(root, "android/build")
        os.makedirs(self.apk_dir)
        open(os.path.join(self.apk_dir, "LittleBrowser-android-arm64.apk"), "w").close()
        self.bundle(bundle_crash_files.MAP, bundle_crash_files.SYMBOLS + "arm64-v8a/libchrome.so.dbg")

    def bundle(self, *names, cpu="arm64"):
        """<cpu>'s signed bundle, holding files called <names>."""
        with zipfile.ZipFile(os.path.join(self.apk_dir, f"LittleBrowser-android-{cpu}.aab"), "w") as z:
            for name in names:
                z.writestr(name, "")

    def env(self, **extra):
        env = {k: v for k, v in os.environ.items()
               if not k.startswith(("LB_", "AWS_"))}
        env.update(PATH=f"{self.stub}/bin:{os.environ['PATH']}", STUB=self.stub,
                   REAL_SCRIPTS=os.path.join(ANDROID, "scripts"),
                   LB_SIGNING_KEYS_DIR=self.keys, LB_DOWNLOADS_BUCKET="bucket",
                   LB_DOWNLOADS_URL="https://downloads.invalid", LB_AWS_REGION="r")
        env.update(extra)
        return env

    def run_script(self, script, *args, **env):
        return subprocess.run(["bash", os.path.join(self.root, "android/scripts", script), *args],
                              env=self.env(**env), capture_output=True, text=True)

    def log(self):
        path = os.path.join(self.stub, "log")
        if not os.path.exists(path):
            return []
        with open(path) as f:
            return [line for line in f.read().splitlines() if not line.startswith("aws ")]

    def account(self):
        os.makedirs(self.keys, exist_ok=True)
        with open(os.path.join(self.keys, "play-service-account.json"), "w") as f:
            f.write("{}")

    def listed(self, name, releases):
        """releases.json with <releases>: <name> is s3/releases.json, the bucket's, or after.json,
        the one publish-release.sh writes."""
        with open(os.path.join(self.stub, name), "w") as f:
            json.dump({"releases": releases}, f)

    def in_fdroid(self, *codes):
        os.makedirs(os.path.join(self.stub, "s3/fdroid/repo"), exist_ok=True)
        with open(os.path.join(self.stub, "s3/fdroid/repo/index-v2.json"), "w") as f:
            json.dump({"packages": {"app.littlebrowser.browser": {"versions": {
                str(c): {"manifest": {"versionCode": c}} for c in codes}}}}, f)


class FetchSecretsTest(Jobs):
    def test_writes_each_secret_with_a_value(self):
        os.makedirs(os.path.join(self.stub, "secrets"))
        for sid, value in (("little-browser_signing_android-app-signing", '{"a": 1}'),
                           ("little-browser_play_service-account", '{"p": 2}')):
            with open(os.path.join(self.stub, "secrets", sid), "w") as f:
                f.write(value)
        result = self.run_script("fetch-secrets.sh", self.keys, "android-app-signing", "android-upload",
                                 "play-service-account")
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(sorted(os.listdir(self.keys)), ["android-app-signing.json", "play-service-account.json"])
        with open(os.path.join(self.keys, "play-service-account.json")) as f:
            self.assertEqual(f.read(), '{"p": 2}')
        self.assertEqual(oct(os.stat(os.path.join(self.keys, "android-app-signing.json")).st_mode & 0o777), "0o600")
        self.assertEqual(oct(os.stat(self.keys).st_mode & 0o777), "0o700")
        self.assertIn("little-browser/signing/android-upload has no value yet", result.stdout)
        self.assertNotIn('{"a": 1}', result.stdout + result.stderr)

    def test_unknown_secret(self):
        result = self.run_script("fetch-secrets.sh", self.keys, "sparkle-ed25519")
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("no secret called sparkle-ed25519", result.stderr)


class PackageTest(Jobs):
    # Signing only, with Play's service account key there or not: Play is its own job's.
    def test_signs_and_sends_nothing_to_play(self):
        for account in (False, True):
            if account:
                self.account()
            result = self.run_script("package-android.sh", RELEASE, "arm64")
            self.assertEqual(result.returncode, 0, result.stderr)
            self.assertEqual(self.log(), [f"sign.sh arm64 {RELEASE} {self.apk_dir}"])
            os.remove(os.path.join(self.stub, "log"))

    def test_a_failed_signing_fails(self):
        executable(os.path.join(self.root, "android/scripts/sign.sh"), "#!/bin/sh\nexit 1\n")
        self.assertNotEqual(self.run_script("package-android.sh", RELEASE, "arm64").returncode, 0)


class PublishTest(Jobs):
    NOTES = ["Chromium 158.0.8127.107, with security fixes.", "Faster tabs."]

    def setUp(self):
        super().setUp()
        self.listed("after.json", [{"version": RELEASE, "notes": self.NOTES, "files": [
            {"platform": "android", "arch": "arm64"}]}])

    # The APK goes out without Google Play, whether Play's key is there or not.
    def test_every_step(self):
        for account in (False, True):
            if account:
                self.account()
                shutil.rmtree(os.path.join(self.stub, "s3"))
                os.makedirs(os.path.join(self.stub, "s3"))
                os.remove(os.path.join(self.stub, "log"))
            result = self.run_script("publish-android.sh", RELEASE, "arm64")
            self.assertEqual(result.returncode, 0, result.stderr)
            apk = f"{self.apk_dir}/LittleBrowser-android-arm64.apk"
            self.assertEqual(self.log(), [f"publish-release.sh {RELEASE} {apk}",
                                          f"fdroid-repo.sh {RELEASE} {apk}"])

    # A job that failed at F-Droid is run again: the APK isn't published twice.
    def test_a_second_run_skips_what_is_done(self):
        shutil.copy(os.path.join(self.stub, "after.json"), os.path.join(self.stub, "s3/releases.json"))
        self.in_fdroid(812710714, 812710724)
        result = self.run_script("publish-android.sh", RELEASE, "arm64")
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(self.log(), [])
        self.assertIn("already on the downloads host", result.stdout)
        self.assertIn("already in the F-Droid repository", result.stdout)

    # Another CPU's file in the release doesn't count as this one's.
    def test_another_cpus_file_is_not_this_ones(self):
        self.listed("s3/releases.json", [{"version": RELEASE, "files": [
            {"platform": "android", "arch": "x64"}, {"platform": "macos", "arch": "arm64"}]}])
        result = self.run_script("publish-android.sh", RELEASE, "arm64")
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(self.log()[0].split()[0], "publish-release.sh")

    # The APK uploaded, but the job failed before the index listing it: F-Droid isn't done.
    def test_fdroid_is_done_when_its_index_lists_the_apk(self):
        shutil.copy(os.path.join(self.stub, "after.json"), os.path.join(self.stub, "s3/releases.json"))
        self.in_fdroid(812710714)
        open(os.path.join(self.stub, "s3/fdroid/repo/app.littlebrowser.browser_812710724.apk"), "w").close()
        result = self.run_script("publish-android.sh", RELEASE, "arm64")
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(self.log()[0].split()[0], "fdroid-repo.sh")

    def test_a_release_still_unlisted_after_publishing_stops(self):
        self.listed("after.json", [])
        result = self.run_script("publish-android.sh", RELEASE, "arm64")
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("releases.json doesn't list 158.0.8127.107-3's android-arm64 APK", result.stderr)
        self.assertNotIn("fdroid-repo.sh", " ".join(self.log()))

    def test_no_apk(self):
        path = os.path.join(self.apk_dir, "LittleBrowser-android-arm64.apk")
        os.remove(path)
        result = self.run_script("publish-android.sh", RELEASE, "arm64")
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("arm64.apk: the package job makes it", result.stderr)
        self.assertEqual(self.log(), [])

    # The bundle isn't the publish job's: it doesn't need it.
    def test_no_bundle_is_needed(self):
        os.remove(os.path.join(self.apk_dir, "LittleBrowser-android-arm64.aab"))
        self.assertEqual(self.run_script("publish-android.sh", RELEASE, "arm64").returncode, 0)

    def test_usage(self):
        for args in ((RELEASE,), (RELEASE, "x86")):
            result = self.run_script("publish-android.sh", *args)
            self.assertNotEqual(result.returncode, 0, args)
            self.assertIn("usage: publish-android.sh", result.stderr)


class PlayTest(Jobs):
    NOTES = PublishTest.NOTES

    def setUp(self):
        super().setUp()
        self.published("arm64", "x64")

    def published(self, *cpus):
        """RELEASE's APKs for <cpus> in the bucket's releases.json, beside its macOS builds and
        between two releases that have every file."""
        def release(version, notes, android):
            return {"version": version, "notes": notes, "files": [
                {"platform": p, "arch": a} for p, archs in (("macos", ("arm64", "x64")), ("android", android))
                for a in archs]}
        self.listed("s3/releases.json", [release("158.0.8127.107-4", ["Newer."], ("arm64", "x64")),
                                         release(RELEASE, self.NOTES, cpus),
                                         release("158.0.8127.107-2", ["Older."], ("arm64", "x64"))])

    def x64_bundle(self):
        """x64's bundle, which only the promote job has beside arm64's."""
        self.bundle(bundle_crash_files.MAP, bundle_crash_files.SYMBOLS + "x86_64/libchrome.so.dbg", cpu="x64")

    # Each CPU's job has its own bundle only.
    def test_upload_to_the_internal_track(self):
        self.account()
        for cpu, code in (("arm64", 812710724), ("x64", 812710729)):
            if cpu == "x64":
                os.remove(os.path.join(self.stub, "log"))
                os.remove(os.path.join(self.apk_dir, "LittleBrowser-android-arm64.aab"))
                self.x64_bundle()
            result = self.run_script("play-android.sh", "upload", RELEASE, cpu)
            self.assertEqual(result.returncode, 0, result.stderr)
            self.assertEqual(self.log(), [
                f"play.py upload {self.apk_dir}/LittleBrowser-android-{cpu}.aab --release {RELEASE} "
                f"--version-code {code} --track internal "
                f"account={self.keys}/play-service-account.json"])

    def test_upload_without_play_sends_nothing(self):
        result = self.run_script("play-android.sh", "upload", RELEASE, "arm64")
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(self.log(), [])
        self.assertIn("no Google Play service account key yet", result.stderr)

    def test_a_failed_upload_fails(self):
        self.account()
        open(os.path.join(self.stub, "play-fails"), "w").close()
        result = self.run_script("play-android.sh", "upload", RELEASE, "arm64")
        self.assertNotEqual(result.returncode, 0)
        self.assertNotIn("is on Play's internal track", result.stderr)

    # The bundle goes to the testers all the same; the job's failure, which stops nothing, says so.
    def test_a_bundle_play_cant_read_crash_stacks_of_is_sent_and_then_fails(self):
        self.account()
        for held, lacks in ((bundle_crash_files.MAP, "the native function names"),
                            (bundle_crash_files.SYMBOLS + "arm64-v8a/libchrome.so.dbg",
                             "R8's map of the Java names")):
            self.bundle(held)
            result = self.run_script("play-android.sh", "upload", RELEASE, "arm64")
            self.assertEqual(result.returncode, 1, result.stderr)
            self.assertIn(f"arm64.aab lacks {lacks}\n", result.stderr)
            self.assertIn(f"{RELEASE} is on Play's internal track, but", result.stderr)
            self.assertEqual([line.split()[1] for line in self.log()], ["upload"])
            os.remove(os.path.join(self.stub, "log"))

    def test_promote(self):
        self.account()
        self.x64_bundle()
        result = self.run_script("play-android.sh", "promote", RELEASE)
        self.assertEqual(result.returncode, 0, result.stderr)
        account = f"account={self.keys}/play-service-account.json"
        log = self.log()
        self.assertEqual(len(log), 2, log)
        # Both CPUs' builds in one release.
        self.assertRegex(log[0], rf"^play.py promote --release {RELEASE} --track production --notes \S+ "
                                 rf"--build 812710724 {self.apk_dir}/LittleBrowser-android-arm64.aab "
                                 rf"--build 812710729 {self.apk_dir}/LittleBrowser-android-x64.aab {account}$")
        self.assertEqual(log[1], f"play.py listing {self.root}/android/listing {account}")
        with open(os.path.join(self.stub, "notes")) as f:
            self.assertEqual(f.read().splitlines(), self.NOTES)

    # The internal job may have failed before it looked.
    def test_promote_warns_of_a_bundle_play_cant_read_crash_stacks_of(self):
        self.account()
        self.x64_bundle()
        self.assertNotIn("crash stacks",
                         self.run_script("play-android.sh", "promote", RELEASE).stderr)
        for cpu, other in (("arm64", "x64"), ("x64", "arm64")):
            os.remove(os.path.join(self.stub, "log"))
            self.bundle(bundle_crash_files.MAP, bundle_crash_files.SYMBOLS + "abi/libchrome.so.dbg", cpu=other)
            self.bundle(cpu=cpu)
            result = self.run_script("play-android.sh", "promote", RELEASE)
            self.assertEqual(result.returncode, 0, result.stderr)
            self.assertIn(f"warning: Play Console can't read all of {RELEASE}'s {cpu} crash stacks", result.stderr)
            self.assertNotIn(f"{RELEASE}'s {other} crash stacks", result.stderr)
            self.assertEqual([line.split()[1] for line in self.log()], ["promote", "listing"])

    def test_a_failed_step_of_promote_fails(self):
        self.account()
        self.x64_bundle()
        for step, ran in (("promote", ["promote"]), ("listing", ["promote", "listing"])):
            fails = os.path.join(self.stub, f"{step}-fails")
            open(fails, "w").close()
            result = self.run_script("play-android.sh", "promote", RELEASE)
            self.assertNotEqual(result.returncode, 0, step)
            self.assertEqual([line.split()[1] for line in self.log()], ran)
            os.remove(fails)
            os.remove(os.path.join(self.stub, "log"))

    def test_the_closed_test_track(self):
        self.account()
        self.x64_bundle()
        result = self.run_script("play-android.sh", "promote", RELEASE, LB_PLAY_TRACK="alpha")
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn("--track alpha", self.log()[0])

    # Play's notes are the website's: every CPU's APK is published first.
    def test_promote_waits_for_the_published_apks(self):
        self.account()
        self.x64_bundle()
        for published, waits_for in (("x64", "arm64"), ("arm64", "x64")):
            self.published(published)
            result = self.run_script("play-android.sh", "promote", RELEASE)
            self.assertNotEqual(result.returncode, 0)
            self.assertIn(f"android-{waits_for}-publish publishes it first", result.stderr)
            self.assertEqual(self.log(), [])

    def test_promote_without_play_fails(self):
        self.x64_bundle()
        result = self.run_script("play-android.sh", "promote", RELEASE)
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("no Google Play service account key yet", result.stderr)
        self.assertEqual(self.log(), [])

    def test_a_dry_run_sends_nothing_to_play(self):
        self.account()
        self.x64_bundle()
        result = self.run_script("play-android.sh", "promote", RELEASE, LB_DRY_RUN="1")
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(self.log(), [])
        self.assertIn("dry run: would run play.py promote --release 158.0.8127.107-3", result.stdout)
        for code in (812710724, 812710729):
            self.assertIn(f"--build {code} ", result.stdout)
        self.assertIn("Faster tabs.", result.stdout)

    # It warns of what the real run would.
    def test_dry_run_checks_the_crash_files(self):
        self.account()
        self.bundle(cpu="x64")
        result = self.run_script("play-android.sh", "promote", RELEASE, LB_DRY_RUN="1")
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn(f"Play Console can't read all of {RELEASE}'s x64 crash stacks", result.stderr)
        self.assertNotIn("arm64 crash stacks", result.stderr)
        self.assertEqual(self.log(), [])

    # Its form comes first: releases.json lists no such release either.
    def test_promote_a_release_with_the_tags_v(self):
        self.account()
        self.x64_bundle()
        result = self.run_script("play-android.sh", "promote", f"v{RELEASE}")
        self.assertNotEqual(result.returncode, 0)
        self.assertIn(f"v{RELEASE} is not <Chromium version>-<revision 1 to 10>", result.stderr)
        self.assertEqual(self.log(), [])

    def test_no_bundle(self):
        self.account()
        for args, lacks in ((("promote", RELEASE), "x64"), (("upload", RELEASE, "x64"), "x64"),
                            (("promote", RELEASE), "arm64"), (("upload", RELEASE, "arm64"), "arm64")):
            if lacks == "arm64" and os.path.exists(f"{self.apk_dir}/LittleBrowser-android-arm64.aab"):
                self.x64_bundle()
                os.remove(f"{self.apk_dir}/LittleBrowser-android-arm64.aab")
            result = self.run_script("play-android.sh", *args)
            self.assertNotEqual(result.returncode, 0, args)
            self.assertIn(f"{lacks}.aab: the package job makes it", result.stderr)
        self.assertEqual(self.log(), [])

    def test_usage(self):
        for args in ((), ("upload", RELEASE), ("ship", RELEASE, "arm64"), ("upload", RELEASE, "x86"),
                     ("promote",), ("promote", RELEASE, "arm64")):   # one CPU's build is no release
            result = self.run_script("play-android.sh", *args)
            self.assertNotEqual(result.returncode, 0, args)
            self.assertIn("usage: play-android.sh", result.stderr)


class ReleaseHostTest(unittest.TestCase):
    """release-host.sh with a stand-in apt-get: what each job's container gets."""

    def run_host(self, *args):
        tmp = tempfile.mkdtemp(prefix="lb-release-host-")
        self.addCleanup(shutil.rmtree, tmp)
        log = os.path.join(tmp, "apt")
        executable(os.path.join(tmp, "bin/apt-get"), f'#!/bin/sh\necho "$*" >> "{log}"\n')
        env = dict(os.environ, PATH=f"{tmp}/bin:{os.environ['PATH']}")
        result = subprocess.run(["bash", os.path.join(ANDROID, "scripts/release-host.sh"), *args],
                                capture_output=True, text=True, env=env)
        installs = []
        if os.path.exists(log):
            with open(log) as f:
                installs = [line.split() for line in f if line.startswith("install")]
        return result, installs

    BASE = ("awscli", "jq", "openssl", "python3", "curl")
    # Ubuntu's default JDK: fdroidserver runs /usr/lib/jvm/default-java's jarsigner, which only
    # that package installs (fdroidserver alone brings the default Java's runtime, without one).
    SIGNING = BASE + ("apksigner", "default-jdk-headless")

    def test_play_signs_nothing(self):
        result, installs = self.run_host("play")
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(len(installs), 1)
        for package in self.BASE:
            self.assertIn(package, installs[0])
        for package in ("apksigner", "default-jdk-headless", "git", "fdroidserver"):
            self.assertNotIn(package, installs[0])

    def test_package(self):
        result, installs = self.run_host("package")
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(len(installs), 1)
        for package in self.SIGNING:
            self.assertIn(package, installs[0])
        for package in ("git", "fdroidserver"):
            self.assertNotIn(package, installs[0])

    def test_publish_adds_git_and_fdroidserver(self):
        result, installs = self.run_host("publish")
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(len(installs), 1)
        for package in self.SIGNING + ("git", "fdroidserver"):
            self.assertIn(package, installs[0])

    def test_anything_else_is_refused_before_it_installs(self):
        for args in ((), ("release",)):
            result, installs = self.run_host(*args)
            self.assertNotEqual(result.returncode, 0, args)
            self.assertIn("usage: release-host.sh play|package|publish", result.stderr)
            self.assertEqual(installs, [])


if __name__ == "__main__":
    unittest.main()
