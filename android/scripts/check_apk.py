#!/usr/bin/env python3
# This Source Code Form is subject to the terms of the Mozilla Public
# License, v. 2.0. If a copy of the MPL was not distributed with this
# file, You can obtain one at https://mozilla.org/MPL/2.0/.
"""Check that a built APK doesn't ask Android for what Little Browser never uses: the
advertising ID and Android's ad services (android/patches/no-adservices.patch), and foreground
services of the kinds it never runs (android/patches/no-unused-service-permissions.patch).
build.sh runs it on every build, so a Chromium update that brings one back stops the build.

    android/scripts/check_apk.py <Chromium src> <apk>

Reads the APK with the tree's own aapt2 (third_party/android_sdk/public/build-tools/<version>).
"""

import glob
import os
import re
import subprocess
import sys

# Permissions that read the advertising ID or reach Android's ad services.
AD_PERMISSIONS = (
    "com.google.android.gms.permission.AD_ID",
    "android.permission.ACCESS_ADSERVICES_AD_ID",
    "android.permission.ACCESS_ADSERVICES_ATTRIBUTION",
    "android.permission.ACCESS_ADSERVICES_CUSTOM_AUDIENCE",
    "android.permission.ACCESS_ADSERVICES_TOPICS",
)
# Permissions to run a kind of foreground service on Android 14 and later, where the app runs none
# of these. Google Play asks for a declaration and a video of each one an app has.
SERVICE_PERMISSIONS = (
    "android.permission.FOREGROUND_SERVICE_CAMERA",
    "android.permission.FOREGROUND_SERVICE_DATA_SYNC",
    "android.permission.FOREGROUND_SERVICE_MEDIA_PROJECTION",
    "android.permission.FOREGROUND_SERVICE_MICROPHONE",
)
# The manifest property that configures the app's use of ad services.
AD_SERVICES_CONFIG = "android.adservices.AD_SERVICES_CONFIG"


def aapt2(src):
    """The newest build-tools' aapt2 in the tree."""
    found = sorted(glob.glob(os.path.join(src, "third_party/android_sdk/public/build-tools/*/aapt2")),
                   key=lambda p: [int(n) for n in re.findall(r"\d+", os.path.basename(os.path.dirname(p)))])
    if not found:
        sys.exit(f"check_apk: no aapt2 in {src}/third_party/android_sdk/public/build-tools")
    return found[-1]


def problems(permissions, manifest):
    """What the APK asks for that it mustn't: aapt2's `dump permissions` and `dump xmltree` of
    AndroidManifest.xml, as text."""
    asked = set(re.findall(r"name='([^']+)'", permissions))
    found = [f"asks for {p}" for p in AD_PERMISSIONS + SERVICE_PERMISSIONS if p in asked]
    if AD_SERVICES_CONFIG in manifest:
        found.append(f"declares {AD_SERVICES_CONFIG}")
    return found


def main(argv):
    if len(argv) != 3:
        sys.exit("usage: check_apk.py <Chromium src> <apk>")
    src, apk = argv[1], argv[2]
    tool = aapt2(src)
    run = lambda *args: subprocess.run([tool, *args, apk], check=True, capture_output=True,
                                       text=True).stdout
    found = problems(run("dump", "permissions"),
                     run("dump", "xmltree", "--file", "AndroidManifest.xml"))
    if found:
        sys.exit(f"check_apk: {apk} " + "; ".join(found) +
                 " (android/patches/no-adservices.patch, no-unused-service-permissions.patch)")
    print(f"check_apk: {os.path.basename(apk)} asks for nothing it doesn't use")


if __name__ == "__main__":
    main(sys.argv)
