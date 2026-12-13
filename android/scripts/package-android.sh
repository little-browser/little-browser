#!/usr/bin/env bash
# This Source Code Form is subject to the terms of the Mozilla Public
# License, v. 2.0. If a copy of the MPL was not distributed with this
# file, You can obtain one at https://mozilla.org/MPL/2.0/.
#
# Package a release's Android build for one CPU: sign the APK and the App Bundle (sign.sh). CI only
# (the `android-<cpu>-package` job on release tags), after fetch-secrets.sh. Google Play gets the
# bundle in a job of its own (play-android.sh), so a Play that isn't ready stops nothing here.
#
#   android/scripts/package-android.sh <release> <cpu>
#
# Writes android/build/LittleBrowser-android-<cpu>.apk and .aab, the internal test build that
# publish-android.sh and play-android.sh later publish as it is. The keys are files in
# LB_SIGNING_KEYS_DIR.
set -euo pipefail

ANDROID_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
REPO="$(dirname "$ANDROID_DIR")"
# shellcheck source=../../chromium/scripts/lib.sh
source "$REPO/chromium/scripts/lib.sh"   # die

[ $# -eq 2 ] || die "usage: package-android.sh <release> <arm64|x64>"
RELEASE="$1" CPU="$2"
: "${LB_SIGNING_KEYS_DIR:?the folder fetch-secrets.sh wrote}"
OUT="$ANDROID_DIR/build"

"$ANDROID_DIR/scripts/sign.sh" "$CPU" "$RELEASE" "$OUT"
