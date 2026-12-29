# This Source Code Form is subject to the terms of the Mozilla Public
# License, v. 2.0. If a copy of the MPL was not distributed with this
# file, You can obtain one at https://mozilla.org/MPL/2.0/.
"""Tests for check_apk.py, with aapt2 stand-ins that print what the real one prints."""

import os
import shutil
import stat
import subprocess
import sys
import tempfile
import unittest

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import check_apk  # noqa: E402

SCRIPT = os.path.join(os.path.dirname(os.path.abspath(__file__)), "check_apk.py")
BUILD_SH = os.path.join(os.path.dirname(os.path.abspath(__file__)), "build.sh")

# What aapt2 dump permissions prints, as in the 158.0.8127.107 release APK.
PERMISSIONS = """package: app.littlebrowser.browser
uses-permission: name='android.permission.INTERNET'
uses-permission: name='android.permission.CAMERA'
uses-permission-sdk-23: name='android.permission.READ_CONTACTS' maxSdkVersion='36'
"""
MANIFEST = """N: android=http://schemas.android.com/apk/res/android (line=2)
  E: manifest (line=2)
    E: application (line=80)
      E: property (line=1300)
        A: http://schemas.android.com/apk/res/android:name(0x01010003)="android.max_aspect" (Raw: "android.max_aspect")
"""
ATTRIBUTION = "uses-permission-sdk-23: name='android.permission.ACCESS_ADSERVICES_ATTRIBUTION'\n"
DATA_SYNC = "uses-permission: name='android.permission.FOREGROUND_SERVICE_DATA_SYNC'\n"
CONFIG = ('      E: property (line=1315)\n        A: http://schemas.android.com/apk/res/android:name'
          '(0x01010003)="android.adservices.AD_SERVICES_CONFIG" (Raw: "android.adservices.AD_SERVICES_CONFIG")\n')

AAPT2 = """#!/bin/sh
case "$2" in
  permissions) cat "$STUB/permissions" ;;
  xmltree) cat "$STUB/manifest" ;;
esac
"""


class ProblemsTest(unittest.TestCase):
    def test_a_clean_apk(self):
        self.assertEqual(check_apk.problems(PERMISSIONS, MANIFEST), [])

    def test_the_attribution_permission(self):
        self.assertEqual(check_apk.problems(PERMISSIONS + ATTRIBUTION, MANIFEST),
                         ["asks for android.permission.ACCESS_ADSERVICES_ATTRIBUTION"])

    def test_the_advertising_id(self):
        self.assertEqual(
            check_apk.problems(PERMISSIONS + "uses-permission: name='com.google.android.gms.permission.AD_ID'\n",
                               MANIFEST),
            ["asks for com.google.android.gms.permission.AD_ID"])

    def test_the_ad_services_config(self):
        self.assertEqual(check_apk.problems(PERMISSIONS, MANIFEST + CONFIG),
                         ["declares android.adservices.AD_SERVICES_CONFIG"])

    def test_the_service_permissions_nothing_uses(self):
        for kind in ("CAMERA", "DATA_SYNC", "MEDIA_PROJECTION", "MICROPHONE"):
            with self.subTest(kind):
                name = f"android.permission.FOREGROUND_SERVICE_{kind}"
                self.assertEqual(
                    check_apk.problems(PERMISSIONS + f"uses-permission: name='{name}'\n", MANIFEST),
                    [f"asks for {name}"])

    def test_the_service_permissions_in_use_are_fine(self):
        # So is the camera itself, which PERMISSIONS has: websites use it.
        self.assertEqual(check_apk.problems(PERMISSIONS + "".join(
            f"uses-permission: name='android.permission.{name}'\n" for name in (
                "FOREGROUND_SERVICE", "FOREGROUND_SERVICE_MEDIA_PLAYBACK",
                "FOREGROUND_SERVICE_SHORT_SERVICE", "RECORD_AUDIO")), MANIFEST), [])

    def test_a_permission_only_named_like_one(self):
        # A name that merely starts with an ad services permission's isn't one.
        self.assertEqual(check_apk.problems(
            "uses-permission: name='android.permission.ACCESS_ADSERVICES_ATTRIBUTION_EXTRA'\n", MANIFEST), [])


class MainTest(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.mkdtemp(prefix="lb-check-apk-")
        self.addCleanup(shutil.rmtree, self.tmp)
        self.src = os.path.join(self.tmp, "src")
        tools = os.path.join(self.src, "third_party/android_sdk/public/build-tools")
        # The newest build-tools is 37.0.0, though "9.0.0" sorts after it as text.
        for version, text in (("9.0.0", "#!/bin/sh\nexit 7\n"), ("37.0.0", AAPT2)):
            os.makedirs(os.path.join(tools, version))
            path = os.path.join(tools, version, "aapt2")
            with open(path, "w") as f:
                f.write(text)
            os.chmod(path, os.stat(path).st_mode | stat.S_IEXEC)
        self.apk = os.path.join(self.tmp, "ChromePublic.apk")
        open(self.apk, "w").close()

    def check(self, permissions, manifest):
        for name, text in (("permissions", permissions), ("manifest", manifest)):
            with open(os.path.join(self.tmp, name), "w") as f:
                f.write(text)
        return subprocess.run([sys.executable, SCRIPT, self.src, self.apk], capture_output=True,
                              text=True, env=dict(os.environ, STUB=self.tmp))

    def test_passes_a_clean_apk(self):
        result = self.check(PERMISSIONS, MANIFEST)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn("asks for nothing it doesn't use", result.stdout)

    def test_stops_an_apk_with_ad_services(self):
        result = self.check(PERMISSIONS + ATTRIBUTION, MANIFEST + CONFIG)
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("asks for android.permission.ACCESS_ADSERVICES_ATTRIBUTION; "
                      "declares android.adservices.AD_SERVICES_CONFIG", result.stderr)

    def test_stops_an_apk_with_an_unused_service_permission(self):
        result = self.check(PERMISSIONS + DATA_SYNC, MANIFEST)
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("asks for android.permission.FOREGROUND_SERVICE_DATA_SYNC", result.stderr)
        self.assertIn("no-unused-service-permissions.patch", result.stderr)

    def test_needs_aapt2(self):
        shutil.rmtree(os.path.join(self.src, "third_party"))
        result = self.check(PERMISSIONS, MANIFEST)
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("no aapt2", result.stderr)

    def test_build_sh_checks_every_apk(self):
        with open(BUILD_SH) as f:
            self.assertIn('scripts/check_apk.py" "$SRC" "$OUT/apks/ChromePublic.apk"', f.read())


if __name__ == "__main__":
    unittest.main()
