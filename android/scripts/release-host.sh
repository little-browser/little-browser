#!/usr/bin/env bash
# This Source Code Form is subject to the terms of the Mozilla Public
# License, v. 2.0. If a copy of the MPL was not distributed with this
# file, You can obtain one at https://mozilla.org/MPL/2.0/.
#
# Install what the Android release jobs run, in their fresh ubuntu:26.04 container: CI only.
#
#   android/scripts/release-host.sh play      play.py, fetch-secrets.sh
#   android/scripts/release-host.sh package   the same, sign.sh
#   android/scripts/release-host.sh publish   the same, publish-release.sh, fdroid-repo.sh
#
# Ubuntu's own packages: the AWS CLI, jq and Python for every job; apksigner and Ubuntu's default
# JDK (jarsigner, keytool) for signing; and for publishing git (the release notes read the commits)
# and fdroidserver. The JDK is the default one because fdroidserver signs its index with
# /usr/lib/jvm/default-java's jarsigner, and fdroidserver alone brings only that Java's runtime.
set -euo pipefail

case "${1:-}" in
  play) extra=() ;;
  package) extra=(apksigner default-jdk-headless) ;;
  publish) extra=(apksigner default-jdk-headless git fdroidserver) ;;
  *) echo "usage: release-host.sh play|package|publish" >&2; exit 1 ;;
esac
export DEBIAN_FRONTEND=noninteractive
apt-get update -qq
apt-get install -y -qq --no-install-recommends ca-certificates curl jq python3 openssl awscli \
  ${extra[@]+"${extra[@]}"} >/dev/null
