#!/usr/bin/env bash
# This Source Code Form is subject to the terms of the Mozilla Public
# License, v. 2.0. If a copy of the MPL was not distributed with this
# file, You can obtain one at https://mozilla.org/MPL/2.0/.
#
# A release's Android build on Google Play, for one CPU: CI only, after fetch-secrets.sh, in jobs
# of their own, so the APK goes out on downloads.littlebrowser.app whether Play is ready or not.
#
#   android/scripts/play-android.sh upload <release> <cpu>
#       The `android-<cpu>-internal` job: the signed App Bundle (package-android.sh's) on Play's
#       internal track, where our own testers get it within minutes. Without a service account key
#       (Play isn't set up yet) nothing is sent, with a warning. A bundle without what Play reads
#       crash stacks with (bundle_crash_files.py) goes there too, and then the job fails, which
#       stops nothing, so that someone sees it.
#   android/scripts/play-android.sh promote <release> <cpu>
#       The manual `android-<cpu>-play` job, after publish-android.sh: the bundle moves to
#       LB_PLAY_TRACK (production by default; Play's closed test track, "alpha", until Play grants
#       production access), with the release's notes from releases.json, and the store listing
#       is sent again (android/listing). A bundle Play doesn't have is uploaded first. With
#       LB_DRY_RUN=1 it only says what it would send.
#
# Reads android/build/LittleBrowser-android-<cpu>.aab and the service account key in
# LB_SIGNING_KEYS_DIR; promote reads releases.json from LB_DOWNLOADS_BUCKET.
set -euo pipefail

ANDROID_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
REPO="$(dirname "$ANDROID_DIR")"
# shellcheck source=../../chromium/scripts/lib.sh
source "$REPO/chromium/scripts/lib.sh"   # die

USAGE="usage: play-android.sh upload|promote <release> <arm64|x64>"
[ $# -eq 3 ] || die "$USAGE"
STEP="$1" RELEASE="$2" CPU="$3"
case "$STEP" in upload|promote) ;; *) die "$USAGE" ;; esac
case "$CPU" in arm64|x64) ;; *) die "$USAGE" ;; esac
: "${LB_SIGNING_KEYS_DIR:?the folder fetch-secrets.sh wrote}"
AAB="$ANDROID_DIR/build/LittleBrowser-android-$CPU.aab"
[ -f "$AAB" ] || die "no $AAB: the package job makes it"
CODE="$(python3 "$ANDROID_DIR/scripts/version_code.py" "$RELEASE" "$CPU")"
ACCOUNT="$LB_SIGNING_KEYS_DIR/play-service-account.json"

if [ "$STEP" = upload ]; then
  if [ ! -s "$ACCOUNT" ]; then
    echo "warning: no Google Play service account key yet: the bundle isn't uploaded to Play" >&2
    exit 0
  fi
  LB_PLAY_SERVICE_ACCOUNT_FILE="$ACCOUNT" python3 "$ANDROID_DIR/scripts/play.py" upload \
    "$AAB" --release "$RELEASE" --version-code "$CODE" --track internal
  python3 "$ANDROID_DIR/scripts/bundle_crash_files.py" check "$AAB" ||
    die "$RELEASE is on Play's internal track, but Play Console can't read all of its crash stacks." \
      "Running this job again changes nothing: the logs of android-$CPU and its package job say why," \
      "and Play Console takes the files by hand (android/README.md, \"Release\")"
  exit 0
fi

[ -s "$ACCOUNT" ] || die "no Google Play service account key yet (little-browser/play/service-account)"
: "${LB_DOWNLOADS_BUCKET:?}"
TRACK="${LB_PLAY_TRACK:-production}"
TMP="$(mktemp -d)"
trap 'rm -rf "${TMP:?}"' EXIT
# The notes publish-release.sh put in the release, so Play says what the website says.
aws s3 cp --only-show-errors "s3://$LB_DOWNLOADS_BUCKET/releases.json" "$TMP/releases.json"
jq -e --arg v "$RELEASE" --arg a "$CPU" \
  'any(.releases[]; .version == $v and any(.files[]; .platform == "android" and .arch == $a))' \
  "$TMP/releases.json" >/dev/null ||
  die "releases.json doesn't list $RELEASE's android-$CPU APK: android-$CPU-publish publishes it first"
jq -r --arg v "$RELEASE" '.releases[] | select(.version == $v) | .notes // [] | .[]' \
  "$TMP/releases.json" > "$TMP/notes"
PROMOTE=(promote --release "$RELEASE" --version-code "$CODE" --track "$TRACK" --notes "$TMP/notes"
  --bundle "$AAB")
if [ "${LB_DRY_RUN:-0}" = 1 ]; then
  echo "dry run: would run play.py ${PROMOTE[*]}, with these notes:"
  cat "$TMP/notes"
  echo "dry run: and send the store listing (play.py listing $ANDROID_DIR/listing)"
  exit 0
fi
echo "Google Play's $TRACK track"
export LB_PLAY_SERVICE_ACCOUNT_FILE="$ACCOUNT"
# The internal job fails over this, unless it failed at Play first: then this job sends the bundle.
python3 "$ANDROID_DIR/scripts/bundle_crash_files.py" check "$AAB" ||
  echo "warning: Play Console can't read all of $RELEASE's crash stacks (android/README.md, \"Release\")" >&2
python3 "$ANDROID_DIR/scripts/play.py" "${PROMOTE[@]}"
python3 "$ANDROID_DIR/scripts/play.py" listing "$ANDROID_DIR/listing"
