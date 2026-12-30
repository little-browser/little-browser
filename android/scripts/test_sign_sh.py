# This Source Code Form is subject to the terms of the Mozilla Public
# License, v. 2.0. If a copy of the MPL was not distributed with this
# file, You can obtain one at https://mozilla.org/MPL/2.0/.
"""Tests for sign.sh and signing-keys.sh, with keys in a folder (LB_SIGNING_KEYS_DIR) in place of
Secrets Manager. The signing tests use the real keytool, jarsigner and apksigner, and are skipped
where they aren't installed (apksigner: on PATH, or in $ANDROID_HOME's newest build-tools)."""

import base64
import glob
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
from bundle_crash_files import MAP, SYMBOLS  # noqa: E402

ANDROID = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
REPO = os.path.dirname(ANDROID)
RELEASE = "158.0.8127.107-3"


def apksigner_dir():
    if shutil.which("apksigner"):
        return os.path.dirname(shutil.which("apksigner"))
    sdk = os.environ.get("ANDROID_HOME") or os.path.expanduser("~/Library/Android/sdk")
    found = sorted(glob.glob(os.path.join(sdk, "build-tools", "*", "apksigner")))
    return os.path.dirname(found[-1]) if found else None


TOOLS = apksigner_dir() if all(shutil.which(t) for t in ("keytool", "jarsigner", "jq")) else None


class Repo:
    """A stand-in checkout: the scripts, VERSIONS, and an unsigned build of <cpu>."""

    def __init__(self, test):
        self.tmp = tempfile.mkdtemp(prefix="lb-android-sign-")
        test.addCleanup(shutil.rmtree, self.tmp)
        self.root = os.path.join(self.tmp, "repo")
        for rel in ("android/scripts/sign.sh", "android/scripts/signing-keys.sh",
                    "android/scripts/keys.sh", "android/scripts/bundle_crash_files.py",
                    "chromium/scripts/lib.sh"):
            os.makedirs(os.path.dirname(os.path.join(self.root, rel)), exist_ok=True)
            shutil.copy2(os.path.join(REPO, rel), os.path.join(self.root, rel))
        with open(os.path.join(self.root, "chromium/VERSIONS"), "w") as f:
            f.write("CHROMIUM_VERSION=158.0.8127.107\n")
        self.keys = os.path.join(self.tmp, "keys")
        os.makedirs(self.keys)
        self.out = os.path.join(self.tmp, "out")

    def build(self, cpu="arm64"):
        apks = os.path.join(self.root, f"android/build/src/out/{cpu}/apks")
        os.makedirs(apks, exist_ok=True)
        for name in ("ChromePublic.apk", "ChromePublic.aab"):
            with zipfile.ZipFile(os.path.join(apks, name), "w") as z:
                z.writestr("AndroidManifest.xml", "manifest")
                z.writestr("classes.dex", "dex")
                # Chromium's debug signature, which the bundle loses.
                z.writestr("META-INF/MANIFEST.MF", "Manifest-Version: 1.0\n")
                z.writestr("META-INF/CHROMIUM.SF", "sf")
                z.writestr("META-INF/CHROMIUM.RSA", "rsa")
        # What the build job leaves next to the bundle for reading its crash stacks.
        with open(os.path.join(apks, "ChromePublic.aab.mapping"), "w") as f:
            f.write("a.b -> c:\n")
        with zipfile.ZipFile(os.path.join(apks, "ChromePublic.aab.symbols.zip"), "w") as z:
            z.writestr("arm64-v8a/libchrome.so.dbg", "names")

    def run(self, script, *args, env=None, path=None):
        env = {**os.environ, "LB_SIGNING_KEYS_DIR": self.keys, **(env or {})}
        if TOOLS:
            env["PATH"] = f"{TOOLS}:{env['PATH']}"
        if path:
            env["PATH"] = f"{path}:{env['PATH']}"
        if env["LB_SIGNING_KEYS_DIR"] is None:
            del env["LB_SIGNING_KEYS_DIR"]
        return subprocess.run(["bash", os.path.join(self.root, "android/scripts", script), *args],
                              env=env, capture_output=True, text=True)

    def pin(self, name):
        with open(os.path.join(self.root, f"android/signing/{name}-certificate.sha256")) as f:
            return f.read().strip()


class ToolsTest(unittest.TestCase):
    # CI's android-signing-tests job sets it: there the signing tests must run, not skip.
    @unittest.skipUnless(os.environ.get("LB_REQUIRE_SIGNING_TOOLS"), "signing tools not required")
    def test_the_signing_tools_are_there(self):
        self.assertTrue(TOOLS, "keytool, jarsigner, jq and apksigner aren't all installed")


class SignArgsTest(unittest.TestCase):
    def setUp(self):
        self.repo = Repo(self)

    def test_usage(self):
        for args in ((), ("arm64", RELEASE), ("x86", RELEASE, "out"), ("aarch64", RELEASE, "out")):
            result = self.repo.run("sign.sh", *args)
            self.assertNotEqual(result.returncode, 0, args)
            self.assertIn("usage: sign.sh", result.stderr, args)

    def test_not_a_release(self):
        for release in ("158.0.8127.107", "158.0.8127.107-11", "158.0.8127.88-1"):
            result = self.repo.run("sign.sh", "arm64", release, self.repo.out)
            self.assertNotEqual(result.returncode, 0, release)
            self.assertIn(f"release {release} is not", result.stderr, release)

    def test_no_build(self):
        result = self.repo.run("sign.sh", "arm64", RELEASE, self.repo.out)
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("ChromePublic.apk: build.sh arm64 with LB_RELEASE=", result.stderr)

    def test_keys_usage(self):
        for args in ((), ("create",), ("create", "other"), ("play-export", "a", "b")):
            result = self.repo.run("signing-keys.sh", *args)
            self.assertNotEqual(result.returncode, 0, args)
            self.assertIn("usage: signing-keys.sh", result.stderr, args)


# Secrets Manager that can't be read (throttled) but can be written, and logs every call.
FLAKY_AWS = """#!/bin/sh
echo "aws $*" >> "$STUB_LOG"
case "$*" in
  *get-secret-value*) echo "An error occurred (ThrottlingException) when calling GetSecretValue" >&2; exit 254 ;;
esac
"""

# pepk: logs its arguments and the keystore it was given.
JAVA = """#!/bin/sh
echo "java $*" >> "$STUB_LOG"
for a in "$@"; do
  case "$a" in --keystore=*) echo "keystore: $(cat "${a#--keystore=}")" >> "$STUB_LOG" ;; esac
done
"""

# python3 that logs its arguments, then runs the real one.
PYTHON = """#!/bin/sh
echo "python3 $*" >> "$STUB_LOG"
exec "$REAL_PYTHON3" "$@"
"""

# The real apksigner, printing a signer as build-tools 37 does ("V3.0 Signer: certificate ...")
# where older ones print "Signer #1 certificate ...".
APKSIGNER_37 = """#!/usr/bin/env bash
if [ "$1" = verify ]; then
  "$REAL_APKSIGNER" "$@" | sed 's/^Signer #1 /V3.0 Signer: /'
  exit "${PIPESTATUS[0]}"
fi
exec "$REAL_APKSIGNER" "$@"
"""


class SigningKeysTest(unittest.TestCase):
    """signing-keys.sh with stand-ins, where the real tools aren't needed."""

    def setUp(self):
        self.repo = Repo(self)
        self.bin = os.path.join(self.repo.tmp, "bin")
        os.makedirs(self.bin)
        self.log = os.path.join(self.repo.tmp, "log")
        open(self.log, "w").close()

    def logged(self):
        with open(self.log) as f:
            return f.read()

    def run_keys(self, *args, **env):
        return self.repo.run("signing-keys.sh", *args, path=self.bin,
                             env={"STUB_LOG": self.log, **env})

    def test_a_secret_that_cant_be_read_is_never_overwritten(self):
        executable(os.path.join(self.bin, "aws"), FLAKY_AWS)
        result = self.run_keys("create", "android-app-signing", LB_SIGNING_KEYS_DIR=None,
                               LB_AWS_REGION="eu-west-1")
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("can't read little-browser/signing/android-app-signing", result.stderr)
        self.assertNotIn("put-secret-value", self.logged())
        self.assertFalse(os.path.exists(os.path.join(self.repo.root, "android/signing")))

    def keystore(self):
        with open(os.path.join(self.repo.keys, "android-app-signing.json"), "w") as f:
            json.dump({"keystore_base64": base64.b64encode(b"the keystore").decode(),
                       "alias": "android-app-signing", "password": "pepk-pass"}, f)
        for name in ("pepk.jar", "encryption.pem"):
            open(os.path.join(self.repo.tmp, name), "w").close()
        executable(os.path.join(self.bin, "java"), JAVA)

    def play_export(self, pepk="pepk.jar", enc="encryption.pem"):
        return self.run_keys("play-export", os.path.join(self.repo.tmp, pepk),
                             os.path.join(self.repo.tmp, enc), os.path.join(self.repo.tmp, "out.zip"))

    def test_play_export(self):
        self.keystore()
        result = self.play_export()
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn("both are pepk-pass", result.stdout)
        log = self.logged()
        self.assertIn(f"java -jar {self.repo.tmp}/pepk.jar --keystore=", log)
        for arg in ("--alias=android-app-signing", f"--output={self.repo.tmp}/out.zip", "--include-cert",
                    "--rsa-aes-encryption", f"--encryption-key-path={self.repo.tmp}/encryption.pem"):
            self.assertIn(f" {arg}", log)
        self.assertIn("keystore: the keystore", log)

    def test_play_export_needs_its_files_and_the_key(self):
        self.keystore()
        for pepk, enc in (("missing.jar", "encryption.pem"), ("pepk.jar", "missing.pem")):
            result = self.play_export(pepk, enc)
            self.assertNotEqual(result.returncode, 0)
            self.assertIn("no such file: ", result.stderr)
        os.remove(os.path.join(self.repo.keys, "android-app-signing.json"))
        result = self.play_export()
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("little-browser/signing/android-app-signing has no key yet", result.stderr)
        self.assertNotIn("java", self.logged())


@unittest.skipUnless(TOOLS, "needs keytool, jarsigner, jq and apksigner")
class SignTest(unittest.TestCase):
    def setUp(self):
        self.repo = Repo(self)
        self.repo.build("arm64")
        for name in ("android-app-signing", "android-upload"):
            result = self.repo.run("signing-keys.sh", "create", name)
            self.assertEqual(result.returncode, 0, result.stderr)

    def sign(self, cpu="arm64"):
        return self.repo.run("sign.sh", cpu, RELEASE, self.repo.out)

    def test_signing_keys_stores_and_pins(self):
        with open(os.path.join(self.repo.keys, "android-app-signing.json")) as f:
            secret = json.load(f)
        self.assertEqual(sorted(secret), ["alias", "keystore_base64", "password"])
        self.assertEqual(secret["alias"], "android-app-signing")
        self.assertRegex(self.repo.pin("app"), r"^[0-9a-f]{64}$")
        self.assertNotEqual(self.repo.pin("app"), self.repo.pin("upload"))
        self.assertEqual(oct(os.stat(os.path.join(self.repo.keys, "android-app-signing.json")).st_mode & 0o777),
                         "0o600")

    def test_the_new_password_is_on_no_command_line(self):
        os.remove(os.path.join(self.repo.keys, "android-upload.json"))
        log = os.path.join(self.repo.tmp, "log")
        bin_dir = os.path.join(self.repo.tmp, "bin")
        os.makedirs(bin_dir)
        executable(os.path.join(bin_dir, "python3"), PYTHON)
        result = self.repo.run("signing-keys.sh", "create", "android-upload", path=bin_dir,
                               env={"STUB_LOG": log, "REAL_PYTHON3": shutil.which("python3")})
        self.assertEqual(result.returncode, 0, result.stderr)
        with open(os.path.join(self.repo.keys, "android-upload.json")) as f:
            password = json.load(f)["password"]
        with open(log) as f:
            calls = f.read()
        self.assertIn("python3 -c", calls)
        self.assertNotIn(password, calls)

    def test_upload_certificate(self):
        out = os.path.join(self.repo.tmp, "upload.pem")
        result = self.repo.run("signing-keys.sh", "upload-certificate", out)
        self.assertEqual(result.returncode, 0, result.stderr)
        with open(out) as f:
            pem = f.read()
        self.assertTrue(pem.startswith("-----BEGIN CERTIFICATE-----"), pem[:40])
        self.assertNotIn("PRIVATE KEY", pem)
        printed = subprocess.run(["keytool", "-printcert", "-file", out], capture_output=True, text=True)
        self.assertIn(":".join(self.repo.pin("upload")[i:i + 2] for i in range(0, 64, 2)).upper(),
                      printed.stdout)

    def test_an_upload_certificate_that_isnt_the_pinned_one_stops(self):
        with open(os.path.join(self.repo.root, "android/signing/upload-certificate.sha256"), "w") as f:
            f.write("0" * 64 + "\n")
        out = os.path.join(self.repo.tmp, "upload.pem")
        result = self.repo.run("signing-keys.sh", "upload-certificate", out)
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("not android/signing/upload-certificate.sha256's", result.stderr)
        self.assertFalse(os.path.exists(out))

    def test_a_key_is_never_replaced(self):
        pin = self.repo.pin("app")
        result = self.repo.run("signing-keys.sh", "create", "android-app-signing")
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("already holds a key; it is never replaced", result.stderr)
        self.assertEqual(self.repo.pin("app"), pin)

    def test_signs_the_apk_and_the_bundle(self):
        result = self.sign()
        self.assertEqual(result.returncode, 0, result.stderr)
        apk = os.path.join(self.repo.out, "LittleBrowser-android-arm64.apk")
        aab = os.path.join(self.repo.out, "LittleBrowser-android-arm64.aab")
        self.assertIn(f"signed: {apk}", result.stdout)
        self.assertIn(f"signed: {aab}", result.stdout)
        verify = subprocess.run([os.path.join(TOOLS, "apksigner"), "verify", "--min-sdk-version",
                                 "29", "--print-certs", apk], capture_output=True, text=True)
        self.assertEqual(verify.returncode, 0, verify.stderr)
        self.assertIn(self.repo.pin("app"), verify.stdout.replace(":", "").lower())
        verify = subprocess.run(["jarsigner", "-verify", "-strict", aab], capture_output=True,
                                text=True)
        self.assertIn("jar verified", verify.stdout)
        with zipfile.ZipFile(aab) as z:
            names = z.namelist()
            self.assertEqual(z.read(MAP), b"a.b -> c:\n")
            # Signed with the rest: Play refuses a bundle with files its signature doesn't cover.
            signed = z.read("META-INF/MANIFEST.MF").replace(b"\r\n ", b"").decode()
        for name in (MAP, SYMBOLS + "arm64-v8a/libchrome.so.dbg", "classes.dex"):
            self.assertIn(f"Name: {name}\r\n", signed)
        self.assertNotIn("META-INF/CHROMIUM.SF", names)
        self.assertNotIn("META-INF/CHROMIUM.RSA", names)
        self.assertIn("META-INF/ANDROID-.SF", names)   # jarsigner's, named after the alias
        self.assertIn("classes.dex", names)
        self.assertFalse(os.path.exists(apk + ".idsig"))

    def test_reads_build_tools_37s_signer_lines(self):
        bin_dir = os.path.join(self.repo.tmp, "bin")
        os.makedirs(bin_dir)
        executable(os.path.join(bin_dir, "apksigner"), APKSIGNER_37)
        result = self.repo.run("sign.sh", "arm64", RELEASE, self.repo.out, path=bin_dir,
                               env={"REAL_APKSIGNER": os.path.join(TOOLS, "apksigner")})
        self.assertEqual(result.returncode, 0, result.stderr)

    def test_a_key_that_isnt_the_pinned_one_stops(self):
        with open(os.path.join(self.repo.root, "android/signing/app-certificate.sha256"), "w") as f:
            f.write("0" * 64 + "\n")
        result = self.sign()
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("not android/signing/app-certificate.sha256's", result.stderr)

    def test_the_bundle_key_is_pinned_too(self):
        # The upload key where the app key belongs: the APK's check passes, the bundle's doesn't.
        shutil.copy(os.path.join(self.repo.root, "android/signing/upload-certificate.sha256"),
                    os.path.join(self.repo.tmp, "upload"))
        shutil.copy(os.path.join(self.repo.root, "android/signing/app-certificate.sha256"),
                    os.path.join(self.repo.root, "android/signing/upload-certificate.sha256"))
        result = self.sign()
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("not android/signing/upload-certificate.sha256's", result.stderr)

    def test_no_key_stops(self):
        os.remove(os.path.join(self.repo.keys, "android-upload.json"))
        result = self.sign()
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("little-browser/signing/android-upload has no key yet", result.stderr)

    def test_a_malformed_secret_stops(self):
        with open(os.path.join(self.repo.keys, "android-app-signing.json"), "w") as f:
            f.write('{"alias": "a"}')
        result = self.sign()
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("isn't a JSON object with keystore_base64, alias and password", result.stderr)

    def test_no_password_on_any_command_line(self):
        with open(os.path.join(self.repo.keys, "android-app-signing.json")) as f:
            password = json.load(f)["password"]
        with open(os.path.join(self.repo.root, "android/scripts/sign.sh")) as f:
            script = f.read()
        self.assertNotIn("--ks-pass pass:", script)
        self.assertNotIn("-storepass \"", script)
        result = self.sign()
        self.assertNotIn(password, result.stdout + result.stderr)


if __name__ == "__main__":
    unittest.main()
