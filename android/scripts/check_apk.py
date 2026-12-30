#!/usr/bin/env python3
# This Source Code Form is subject to the terms of the Mozilla Public
# License, v. 2.0. If a copy of the MPL was not distributed with this
# file, You can obtain one at https://mozilla.org/MPL/2.0/.
"""Check that what a build made doesn't ask Android for what Little Browser never uses, nor open to
other apps what only the browser may start, nor has in it what our patches take out of its code:

- the advertising ID and Android's ad services (android/patches/no-adservices.patch);
- foreground services of kinds it never runs (android/patches/no-unused-service-permissions.patch);
- the AI agent's service, with which any app could stop the browser, and the broadcast that stands in
  for Android's own word that a web app is gone (android/patches/no-test-entry-points-manifest.patch);
- profiling by a computer trusted for USB debugging
  (android/patches/no-test-manifest-entries.patch);
- in the native library, the push service's test servers (android/patches/web-push-address.patch);
- in the Java, the hook that timed calls to Android's services
  (android/patches/no-binder-timing.patch).

build.sh runs it on every build, on a release's bundle for Google Play too, so a Chromium update
that brings one back stops the build.

    android/scripts/check_apk.py <Chromium src> <apk or aab>...

Reads an APK with the tree's own aapt2 (third_party/android_sdk/public/build-tools/<version>), and
a bundle, every module of it, with its bundletool. The code is searched for text that is there only
with the thing itself.
"""

import glob
import os
import re
import subprocess
import sys
import xml.etree.ElementTree as ElementTree
import zipfile

ANDROID = "{http://schemas.android.com/apk/res/android}"
# Permissions that read the advertising ID or reach Android's ad services.
AD_PERMISSIONS = (
    "com.google.android.gms.permission.AD_ID",
    "android.permission.ACCESS_ADSERVICES_AD_ID",
    "android.permission.ACCESS_ADSERVICES_ATTRIBUTION",
    "android.permission.ACCESS_ADSERVICES_CUSTOM_AUDIENCE",
    "android.permission.ACCESS_ADSERVICES_TOPICS",
)
# Each kind of foreground service has a permission named so, on Android 14 and later, and Google
# Play asks for a declaration and a video of each one an app has.
SERVICE_PERMISSION_PREFIX = "android.permission.FOREGROUND_SERVICE_"
# The kind the app runs. It also runs a short service, which closes the last window: that kind has no
# permission.
SERVICE_PERMISSIONS_IN_USE = ("android.permission.FOREGROUND_SERVICE_MEDIA_PLAYBACK",)
# The manifest property that configures the app's use of ad services.
AD_SERVICES_CONFIG = "android.adservices.AD_SERVICES_CONFIG"
# Starts in the foreground only when the browser itself starts it: started by another app, Android
# stops the browser a few seconds later.
ACTOR_SERVICE = "org.chromium.chrome.browser.actor.ActorForegroundService"
DEBUG_BROADCAST = ("org.chromium.chrome.browser.browserservices."
                   "InstalledWebappBroadcastReceiver.DEBUG")
# Text in the code, by the kind of file it would be in: what it means, and the patch that takes it
# out.
FORBIDDEN_TEXT = {
    "native library": (
        (b"jmt17.google.com", "gives sites the push service's test servers",
         "web-push-address.patch"),
        (b"fcm.googleapis.com/preprod/", "gives sites the push service's test servers",
         "web-push-address.patch"),
    ),
    "Java": (
        (b"setProxyTransactListener", "times calls to Android's services",
         "no-binder-timing.patch"),
    ),
}
# Text the code always has: without it, the file wasn't found or read right.
ALWAYS_TEXT = {
    "native library": b"https://fcm.googleapis.com/fcm/send/",
    "Java": b"Lorg/chromium/chrome/browser/ChromeTabbedActivity;",
}
# Where the code is in an APK and, by module, in a bundle, whichever the CPU.
CODE_FILES = {
    "native library": re.compile(r"(?:[^/]+/)?lib/[^/]+/libchrome\.so"),
    "Java": re.compile(r"(?:[^/]+/dex/)?classes\d*\.dex"),
}
# A browser always has this one: a manifest without it wasn't read right.
ALWAYS_ASKED = "android.permission.INTERNET"


def aapt2(src):
    """The newest build-tools' aapt2 in the tree."""
    found = sorted(glob.glob(os.path.join(src, "third_party/android_sdk/public/build-tools/*/aapt2")),
                   key=lambda p: [int(n) for n in re.findall(r"\d+", os.path.basename(os.path.dirname(p)))])
    if not found:
        sys.exit(f"check_apk: no aapt2 in {src}/third_party/android_sdk/public/build-tools")
    return found[-1]


def run(*command):
    """The command's output; if it fails, what it said about it stops the check."""
    result = subprocess.run(command, capture_output=True, text=True)
    if result.returncode:
        sys.exit(f"check_apk: {os.path.basename(command[0])} failed ({result.returncode}): "
                 f"{(result.stderr or result.stdout).strip()}")
    return result.stdout


def tree_elements(xmltree):
    """The manifest's elements, as (tag, {attribute: value}), from aapt2's `dump xmltree`."""
    elements = []
    for line in xmltree.splitlines():
        if element := re.match(r"\s*E: (\S+)", line):
            elements.append((element[1], {}))
        elif elements and (attribute := re.match(
                r"\s*A: (?:http://schemas\.android\.com/apk/res/android:)?(\w+)(?:\(0x[0-9a-f]+\))?="
                r'(?:"([^"]*)"|(\S+))', line)):
            elements[-1][1][attribute[1]] = attribute[2] if attribute[3] is None else attribute[3]
    return elements


def xml_elements(xml):
    """The same from a manifest's XML, as bundletool prints it."""
    return [(element.tag, {name.replace(ANDROID, ""): value for name, value in element.items()})
            for element in ElementTree.fromstring(xml).iter()]


def manifest(src, path):
    """The elements of an APK's manifest, or of all the manifests of a bundle's modules."""
    if not path.endswith(".aab"):
        return tree_elements(run(aapt2(src), "dump", "xmltree", "--file", "AndroidManifest.xml", path))
    java = os.path.join(src, "third_party/jdk/current/bin/java")
    bundletool = os.path.join(src, "third_party/android_build_tools/bundletool/cipd/bundletool.jar")
    with zipfile.ZipFile(path) as bundle:
        modules = sorted(name.split("/")[0] for name in bundle.namelist()
                         if re.fullmatch(r"[^/]+/manifest/AndroidManifest\.xml", name))
    return [element for module in modules for element in xml_elements(
        run(java, "-jar", bundletool, "dump", "manifest", f"--bundle={path}", f"--module={module}"))]


def problems(elements):
    """What the manifest has that it mustn't, each with the patch that takes it out."""
    asked = {attributes.get("name") for tag, attributes in elements
             if tag.startswith("uses-permission")}
    if ALWAYS_ASKED not in asked:
        return [f"has no {ALWAYS_ASKED}: its manifest wasn't read right"]
    found = [f"asks for {p} (no-adservices.patch)" for p in AD_PERMISSIONS if p in asked]
    if any(tag == "property" and attributes.get("name") == AD_SERVICES_CONFIG
           for tag, attributes in elements):
        found.append(f"declares {AD_SERVICES_CONFIG} (no-adservices.patch)")
    found += [f"asks for {p} (no-unused-service-permissions.patch)" for p in sorted(filter(None, asked))
              if p.startswith(SERVICE_PERMISSION_PREFIX) and p not in SERVICE_PERMISSIONS_IN_USE]
    if any(tag == "service" and attributes.get("name") == ACTOR_SERVICE
           and attributes.get("exported") != "false" for tag, attributes in elements):
        found.append(f"lets other apps start {ACTOR_SERVICE} (no-test-entry-points-manifest.patch)")
    if any(tag == "action" and attributes.get("name") == DEBUG_BROADCAST
           for tag, attributes in elements):
        found.append(f"takes {DEBUG_BROADCAST} from other apps (no-test-entry-points-manifest.patch)")
    if any(tag == "profileable" for tag, _ in elements):
        found.append("lets a computer profile it (no-test-manifest-entries.patch)")
    return found


def code_problems(path):
    """What the code of an APK or a bundle has that it mustn't, each with its patch."""
    found = []
    with zipfile.ZipFile(path) as package:
        for kind, files in CODE_FILES.items():
            wanted = [ALWAYS_TEXT[kind]] + [text for text, _, _ in FORBIDDEN_TEXT[kind]]
            seen = set()
            for name in filter(files.fullmatch, package.namelist()):
                code = package.read(name)
                seen.update(text for text in wanted if text in code)
            if ALWAYS_TEXT[kind] not in seen:
                found.append(f"has no {ALWAYS_TEXT[kind].decode()} in its {kind}: "
                             "it wasn't read right")
            found += [f"{meaning}: {text.decode()} ({patch})"
                      for text, meaning, patch in FORBIDDEN_TEXT[kind] if text in seen]
    return found


def main(argv):
    if len(argv) < 3:
        sys.exit("usage: check_apk.py <Chromium src> <apk or aab>...")
    failed = False
    for path in argv[2:]:
        found = problems(manifest(argv[1], path)) + code_problems(path)
        if found:
            failed = True
            print(f"check_apk: {path} " + "; ".join(found), file=sys.stderr)
        else:
            print(f"check_apk: {os.path.basename(path)}: no ad services, advertising ID, unused "
                  "foreground services, test entry points or developer leftovers")
    if failed:
        sys.exit(1)


if __name__ == "__main__":
    main(sys.argv)
