#!/usr/bin/env bash
# This Source Code Form is subject to the terms of the Mozilla Public
# License, v. 2.0. If a copy of the MPL was not distributed with this
# file, You can obtain one at https://mozilla.org/MPL/2.0/.
#
# Publish a release's Android build for one CPU, after internal testing: CI only (the manual
# `android-<cpu>-publish` job on release tags), after fetch-secrets.sh, with the release role.
#
#   android/scripts/publish-android.sh <release> <cpu>
#
# In order, each step skipped when an earlier run of the job already did it (as the bucket shows
# it, not CloudFront's copy), so a failed job can be run again:
#   1. the signed APK on downloads.littlebrowser.app, in its release in releases.json, which the
#      website reads (desktop/scripts/publish-release.sh: it sets a new release's notes and
#      whether it is a security release, from LB_RELEASE_NOTES and LB_SECURITY_RELEASE);
#   2. the APK in our F-Droid repository, done once the repository's index lists it
#      (fdroid-repo.sh).
# Google Play is the android-<cpu>-play job's, after this one (play-android.sh): the APK goes out
# whether Play is set up or not. LB_DRY_RUN=1 runs both steps as dry runs, which upload nothing.
#
# Reads android/build/LittleBrowser-android-<cpu>.apk (the package job's). Needs what
# publish-release.sh and fdroid-repo.sh need.
set -euo pipefail

ANDROID_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
REPO="$(dirname "$ANDROID_DIR")"
# shellcheck source=../../chromium/scripts/lib.sh
source "$REPO/chromium/scripts/lib.sh"   # die

[ $# -eq 2 ] || die "usage: publish-android.sh <release> <arm64|x64>"
RELEASE="$1" CPU="$2"
case "$CPU" in arm64|x64) ;; *) die "usage: publish-android.sh <release> <arm64|x64>" ;; esac
: "${LB_SIGNING_KEYS_DIR:?the folder fetch-secrets.sh wrote}" "${LB_DOWNLOADS_BUCKET:?}" \
  "${LB_DOWNLOADS_URL:?}"
APK="$ANDROID_DIR/build/LittleBrowser-android-$CPU.apk"
[ -f "$APK" ] || die "no $APK: the package job makes it"
CODE="$(python3 "$ANDROID_DIR/scripts/version_code.py" "$RELEASE" "$CPU")"
DRY="${LB_DRY_RUN:-0}"

TMP="$(mktemp -d)"
trap 'rm -rf "${TMP:?}"' EXIT

# s3_json <key> <file> <empty>: the bucket's <key> in <file>, or <empty> in <file> while the bucket
# has no such object. Any other failure stops the job.
s3_json() {
  if aws s3api head-object --bucket "$LB_DOWNLOADS_BUCKET" --key "$1" >/dev/null 2>&1; then
    aws s3 cp --only-show-errors "s3://$LB_DOWNLOADS_BUCKET/$1" "$2"
  else
    echo "$3" > "$2"
  fi
}
listed() {
  jq -e --arg v "$RELEASE" --arg a "$CPU" \
    'any(.releases[]; .version == $v and any(.files[]; .platform == "android" and .arch == $a))' \
    "$TMP/releases.json" >/dev/null
}

s3_json releases.json "$TMP/releases.json" '{"releases":[]}'
if listed; then
  echo "1. $RELEASE's android-$CPU APK is already on the downloads host"
else
  echo "1. the APK on the downloads host"
  "$REPO/desktop/scripts/publish-release.sh" "$RELEASE" "$APK"
  s3_json releases.json "$TMP/releases.json" '{"releases":[]}'
  listed || [ "$DRY" = 1 ] || die "releases.json doesn't list $RELEASE's android-$CPU APK after publishing it"
fi

s3_json fdroid/repo/index-v2.json "$TMP/index-v2.json" '{}'
if jq -e --argjson c "$CODE" \
    'any(.packages["app.littlebrowser.browser"].versions[]?; .manifest.versionCode == $c)' \
    "$TMP/index-v2.json" >/dev/null; then
  echo "2. the APK is already in the F-Droid repository"
else
  echo "2. the APK in the F-Droid repository"
  "$ANDROID_DIR/scripts/fdroid-repo.sh" "$RELEASE" "$APK"
fi

