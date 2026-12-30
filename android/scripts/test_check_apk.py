# This Source Code Form is subject to the terms of the Mozilla Public
# License, v. 2.0. If a copy of the MPL was not distributed with this
# file, You can obtain one at https://mozilla.org/MPL/2.0/.
"""Tests for check_apk.py, with stand-ins for aapt2 and bundletool that print what the real ones do."""

import os
import shutil
import stat
import subprocess
import sys
import tempfile
import unittest
import zipfile

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import check_apk  # noqa: E402

SCRIPT = os.path.join(os.path.dirname(os.path.abspath(__file__)), "check_apk.py")

ACTOR = "org.chromium.chrome.browser.actor.ActorForegroundService"
DATA_SYNC = "android.permission.FOREGROUND_SERVICE_DATA_SYNC"
ATTRIBUTION = "android.permission.ACCESS_ADSERVICES_ATTRIBUTION"
CONFIG = "android.adservices.AD_SERVICES_CONFIG"
CLEAN = ("android.permission.INTERNET", "android.permission.CAMERA",
         "android.permission.FOREGROUND_SERVICE",
         "android.permission.FOREGROUND_SERVICE_MEDIA_PLAYBACK")


PUSH = b"\0https://fcm.googleapis.com/fcm/send/\0"
ACTIVITY = b"\0Lorg/chromium/chrome/browser/ChromeTabbedActivity;\0"


def tree(permissions=CLEAN, properties=(), exported="false", actions=(), profileable=False):
    """What aapt2 dump xmltree prints for a manifest, as in the 159.0.8154.112 release APK."""
    attribute = "A: http://schemas.android.com/apk/res/android:"
    lines = ["N: android=http://schemas.android.com/apk/res/android (line=2)",
             "  E: manifest (line=2)",
             '    A: package="app.littlebrowser.browser" (Raw: "app.littlebrowser.browser")',
             "    E: uses-permission-sdk-23 (line=10)",
             f"      {attribute}maxSdkVersion(0x01010271)=36",
             f'      {attribute}name(0x01010003)="android.permission.READ_CONTACTS" '
             '(Raw: "android.permission.READ_CONTACTS")']
    for name in permissions:
        lines += ["    E: uses-permission (line=7)",
                  f'      {attribute}name(0x01010003)="{name}" (Raw: "{name}")']
    lines += ["    E: application (line=80)"]
    if profileable:
        lines += ["      E: profileable (line=244)", f"        {attribute}shell(0x01010594)=true"]
    for name in properties:
        lines += ["      E: property (line=1315)",
                  f'        {attribute}name(0x01010003)="{name}" (Raw: "{name}")']
    lines += ["      E: service (line=648)",
              f'        {attribute}name(0x01010003)="{ACTOR}" (Raw: "{ACTOR}")']
    if exported:
        lines += [f"        {attribute}exported(0x01010010)={exported}"]
    lines += [f"        {attribute}foregroundServiceType(0x01010599)=0x00000001",
              "          E: intent-filter (line=649)",
              # Another component's exported="true" isn't the service's.
              "      E: activity (line=700)",
              f'        {attribute}name(0x01010003)="org.example.Main" (Raw: "org.example.Main")',
              f"        {attribute}exported(0x01010010)=true"]
    for name in actions:
        lines += ["          E: intent-filter (line=701)", "            E: action (line=702)",
                  f'              {attribute}name(0x01010003)="{name}" (Raw: "{name}")']
    return "\n".join(lines) + "\n"


def xml(permissions=(), properties=(), exported=None):
    """What bundletool dump manifest prints for one module."""
    lines = ['<manifest xmlns:android="http://schemas.android.com/apk/res/android" '
             'package="app.littlebrowser.browser">']
    lines += [f'  <uses-permission android:maxSdkVersion="36" android:name="{p}"/>' for p in permissions]
    lines += ["  <application>"]
    lines += [f'    <property android:name="{p}" android:resource="@xml/x"/>' for p in properties]
    if exported:
        lines += [f'    <service android:exported="{exported}" android:name="{ACTOR}"/>']
    return "\n".join(lines + ["  </application>", "</manifest>"]) + "\n"


def apk_problems(**manifest):
    return check_apk.problems(check_apk.tree_elements(tree(**manifest)))


class ProblemsTest(unittest.TestCase):
    def test_a_clean_apk(self):
        # The service kind in use is fine, and so is the camera itself: websites use it.
        self.assertEqual(apk_problems(), [])

    def test_the_ad_permissions(self):
        for name in check_apk.AD_PERMISSIONS:
            with self.subTest(name):
                self.assertEqual(apk_problems(permissions=CLEAN + (name,)),
                                 [f"asks for {name} (no-adservices.patch)"])

    def test_the_ad_services_config(self):
        self.assertEqual(apk_problems(properties=("android.max_aspect", CONFIG)),
                         [f"declares {CONFIG} (no-adservices.patch)"])

    def test_every_other_kind_of_service(self):
        # Also the kinds Chromium doesn't ask for today, one that Android doesn't have, and those it
        # has yet to add.
        for kind in ("CAMERA", "DATA_SYNC", "MEDIA_PROJECTION", "MICROPHONE", "LOCATION",
                     "SHORT_SERVICE", "NEW_KIND"):
            with self.subTest(kind):
                name = f"android.permission.FOREGROUND_SERVICE_{kind}"
                self.assertEqual(apk_problems(permissions=CLEAN + (name,)),
                                 [f"asks for {name} (no-unused-service-permissions.patch)"])

    def test_a_permission_only_named_like_one(self):
        # A name that merely starts with an ad services permission's isn't one.
        self.assertEqual(apk_problems(permissions=CLEAN + (ATTRIBUTION + "_EXTRA",)), [])

    def test_the_agents_service_open_to_other_apps(self):
        # Left out, the attribute depends on the service's intent filters: it has to say no.
        for exported in ("true", None):
            with self.subTest(exported):
                self.assertEqual(apk_problems(exported=exported),
                                 [f"lets other apps start {ACTOR} (no-test-entry-points-manifest.patch)"])

    def test_the_broadcast_that_stands_in_for_androids(self):
        name = check_apk.DEBUG_BROADCAST
        self.assertEqual(
            check_apk.problems(check_apk.tree_elements(tree(actions=("android.intent.action.VIEW", name)))),
            [f"takes {name} from other apps (no-test-entry-points-manifest.patch)"])

    def test_profiling_by_a_computer(self):
        self.assertEqual(apk_problems(profileable=True),
                         ["lets a computer profile it (no-test-manifest-entries.patch)"])

    def test_a_manifest_that_wasnt_read(self):
        for text in ("", "aapt2 has a new format\n"):
            with self.subTest(text):
                self.assertEqual(check_apk.problems(check_apk.tree_elements(text)),
                                 ["has no android.permission.INTERNET: its manifest wasn't read right"])

    def test_a_bundles_manifest(self):
        elements = check_apk.xml_elements(xml(CLEAN + (DATA_SYNC, ATTRIBUTION), (CONFIG,), "true"))
        self.assertEqual(check_apk.problems(elements), [
            f"asks for {ATTRIBUTION} (no-adservices.patch)",
            f"declares {CONFIG} (no-adservices.patch)",
            f"asks for {DATA_SYNC} (no-unused-service-permissions.patch)",
            f"lets other apps start {ACTOR} (no-test-entry-points-manifest.patch)"])
        self.assertEqual(check_apk.problems(check_apk.xml_elements(xml(CLEAN, (), "false"))), [])


class CodeTest(unittest.TestCase):
    """What the code has, read from stand-in packages with the real ones' file names."""

    APK = {"lib/arm64-v8a/libchrome.so": PUSH, "classes.dex": b"dex", "classes2.dex": ACTIVITY}
    # A bundle's own code is in its base module or another, compressed.
    AAB = {"base/lib/x86_64/libchrome.so": PUSH, "base/dex/classes.dex": b"dex",
           "chrome/dex/classes.dex": ACTIVITY}

    def found(self, files, compression=zipfile.ZIP_STORED):
        with tempfile.TemporaryDirectory(prefix="lb-check-apk-") as tmp:
            path = os.path.join(tmp, "package")
            with zipfile.ZipFile(path, "w", compression) as package:
                for name, data in files.items():
                    package.writestr(name, data)
            return check_apk.code_problems(path)

    def test_clean_code(self):
        self.assertEqual(self.found(self.APK), [])
        self.assertEqual(self.found(self.AAB, zipfile.ZIP_DEFLATED), [])

    def test_the_push_services_test_servers(self):
        for text in ("jmt17.google.com", "fcm.googleapis.com/preprod/"):
            code = PUSH + b"https://" + text.encode() + b"fcm/send/"
            for files, name in ((self.APK, "lib/arm64-v8a/libchrome.so"),
                                (self.AAB, "base/lib/x86_64/libchrome.so")):
                with self.subTest(text, name=name):
                    self.assertEqual(
                        self.found(dict(files, **{name: code}), zipfile.ZIP_DEFLATED),
                        [f"gives sites the push service's test servers: {text} "
                         "(web-push-address.patch)"])

    def test_timed_calls_in_any_module(self):
        for files, name in ((self.APK, "classes.dex"), (self.AAB, "chrome/dex/classes.dex"),
                            (self.AAB, "base/dex/classes.dex")):
            with self.subTest(name):
                code = files[name] + b"\0setProxyTransactListener\0"
                self.assertEqual(self.found(dict(files, **{name: code}), zipfile.ZIP_DEFLATED), [
                    "times calls to Android's services: setProxyTransactListener "
                    "(no-binder-timing.patch)"])

    def test_code_that_wasnt_read(self):
        # A library or Java under another name, or none, is no pass.
        library = ("has no https://fcm.googleapis.com/fcm/send/ in its native library: "
                   "it wasn't read right")
        java = ("has no Lorg/chromium/chrome/browser/ChromeTabbedActivity; in its Java: "
                "it wasn't read right")
        self.assertEqual(self.found({}), [library, java])
        self.assertEqual(self.found({"lib/arm64-v8a/libother.so": PUSH, "classes.dex": ACTIVITY}),
                         [library])
        self.assertEqual(self.found({"lib/arm64-v8a/libchrome.so": PUSH, "classes.dex": b"dex"}),
                         [java])


class MainTest(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.mkdtemp(prefix="lb-check-apk-")
        self.addCleanup(shutil.rmtree, self.tmp)
        self.src = os.path.join(self.tmp, "src")
        tools = "third_party/android_sdk/public/build-tools"
        # The newest build-tools is 37.0.0, though "9.0.0" sorts after it as text.
        self.tool(f"{tools}/9.0.0/aapt2", "exit 7")
        self.tool(f"{tools}/37.0.0/aapt2",
                  '[ "$1 $2 $3 $4" = "dump xmltree --file AndroidManifest.xml" ] || exit 8\n'
                  'if [ -e "$STUB/broken" ]; then echo "error: could not identify format" >&2; exit 1; fi\n'
                  'cat "$STUB/tree"')
        # bundletool, whose --module picks the manifest; the JVM warns on stderr in passing.
        self.tool("third_party/jdk/current/bin/java",
                  'echo "WARNING: sun.misc.Unsafe" >&2\ncat "$STUB/${6#--module=}.xml"')
        self.apk = os.path.join(self.tmp, "ChromePublic.apk")
        self.package(CodeTest.APK)
        self.aab = os.path.join(self.tmp, "ChromePublic.aab")
        self.bundle(base=xml(CLEAN), chrome=xml(exported="false"))
        self.write("tree", tree())

    def package(self, files):
        with zipfile.ZipFile(self.apk, "w") as apk:
            for name, data in files.items():
                apk.writestr(name, data)

    def write(self, name, text):
        with open(os.path.join(self.tmp, name), "w") as f:
            f.write(text)

    def tool(self, path, script):
        path = os.path.join(self.src, path)
        os.makedirs(os.path.dirname(path))
        with open(path, "w") as f:
            f.write(f"#!/bin/sh\n{script}\n")
        os.chmod(path, os.stat(path).st_mode | stat.S_IEXEC)

    def bundle(self, **modules):
        with zipfile.ZipFile(self.aab, "w") as bundle:
            bundle.writestr("BundleConfig.pb", "")
            bundle.writestr("base/lib/arm64-v8a/libchrome.so", PUSH)
            for name, text in modules.items():
                bundle.writestr(f"{name}/manifest/AndroidManifest.xml", "")
                bundle.writestr(f"{name}/dex/classes.dex", ACTIVITY)
                self.write(f"{name}.xml", text)

    def check(self, *files):
        return subprocess.run([sys.executable, SCRIPT, self.src, *files], capture_output=True,
                              text=True, env=dict(os.environ, STUB=self.tmp))

    def test_passes_a_clean_apk_and_bundle(self):
        result = self.check(self.apk, self.aab)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn("ChromePublic.apk: no ad services", result.stdout)
        self.assertIn("ChromePublic.aab: no ad services", result.stdout)

    def test_stops_an_apk(self):
        self.write("tree", tree(permissions=CLEAN + (ATTRIBUTION, DATA_SYNC)))
        result = self.check(self.apk, self.aab)
        self.assertEqual(result.returncode, 1)
        self.assertIn(f"ChromePublic.apk asks for {ATTRIBUTION} (no-adservices.patch); "
                      f"asks for {DATA_SYNC} (no-unused-service-permissions.patch)", result.stderr)
        self.assertNotIn("ChromePublic.apk", result.stdout)

    def test_stops_an_apk_for_its_code(self):
        self.package(dict(CodeTest.APK, **{"classes.dex": b"setProxyTransactListener"}))
        result = self.check(self.apk)
        self.assertEqual(result.returncode, 1)
        self.assertIn("ChromePublic.apk times calls to Android's services", result.stderr)

    def test_stops_a_bundle_whichever_module_asks(self):
        for module in ("base", "chrome"):
            with self.subTest(module):
                clean = {"base": xml(CLEAN), "chrome": xml()}
                self.bundle(**dict(clean, **{module: xml(CLEAN + (DATA_SYNC,))}))
                result = self.check(self.apk, self.aab)
                self.assertEqual(result.returncode, 1)
                self.assertIn(f"ChromePublic.aab asks for {DATA_SYNC}", result.stderr)

    def test_stops_when_the_tool_fails_and_says_why(self):
        self.write("broken", "")
        result = self.check(self.apk)
        self.assertEqual(result.returncode, 1)
        self.assertIn("aapt2 failed (1): error: could not identify format", result.stderr)

    def test_needs_aapt2(self):
        shutil.rmtree(os.path.join(self.src, "third_party"))
        result = self.check(self.apk)
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("no aapt2", result.stderr)

    def test_needs_a_file(self):
        self.assertIn("usage", self.check().stderr)


if __name__ == "__main__":
    unittest.main()
