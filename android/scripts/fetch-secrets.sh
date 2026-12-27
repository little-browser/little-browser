#!/usr/bin/env bash
# This Source Code Form is subject to the terms of the Mozilla Public
# License, v. 2.0. If a copy of the MPL was not distributed with this
# file, You can obtain one at https://mozilla.org/MPL/2.0/.
#
# Copy Android's release secrets from Secrets Manager into a private folder, for the scripts that
# read keys from LB_SIGNING_KEYS_DIR (sign.sh, fdroid-repo.sh) and for play.py. CI only: the
# Android package, internal, publish and Play jobs run it first, with the role that may read the
# secrets (LB_ANDROID_SIGNING_ROLE_ARN, through the job's GitLab ID token), then drop that role,
# so what they do with the downloads bucket uses the runner's own.
#
#   android/scripts/fetch-secrets.sh <folder> <name>...
#
# <name> is android-app-signing, android-upload or fdroid-repo (little-browser/signing/<name>), or
# play-service-account (little-browser/play/service-account, the service account's JSON key).
# Each becomes <folder>/<name>.json, readable only by its owner; a secret with no value yet
# writes no file, and the script that needs it says so.
set -euo pipefail

ANDROID_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
REPO="$(dirname "$ANDROID_DIR")"
# shellcheck source=../../chromium/scripts/lib.sh
source "$REPO/chromium/scripts/lib.sh"   # die, aws_secret

[ $# -ge 2 ] || die "usage: fetch-secrets.sh <folder> <name>..."
DIR="$1"
shift
mkdir -p "$DIR"
chmod 700 "$DIR"
for name in "$@"; do
  case "$name" in
    android-app-signing|android-upload|fdroid-repo) id="little-browser/signing/$name" ;;
    play-service-account) id="little-browser/play/service-account" ;;
    *) die "fetch-secrets.sh: no secret called $name" ;;
  esac
  value="$(aws_secret "${LB_AWS_REGION:?}" "$id")"
  if [ -z "$value" ]; then
    echo "$id has no value yet"
    continue
  fi
  (umask 077 && printf '%s' "$value" > "$DIR/$name.json")
  echo "$id: read"
done
