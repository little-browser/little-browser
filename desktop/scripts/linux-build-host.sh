#!/usr/bin/env bash
# This Source Code Form is subject to the terms of the Mozilla Public
# License, v. 2.0. If a copy of the MPL was not distributed with this
# file, You can obtain one at https://mozilla.org/MPL/2.0/.
#
# Prepare a fresh ubuntu:26.04 CI container for a Chromium build on the Linux build runners
# (x64: lb-linux-build, lb-linux-release; arm64 on Graviton: lb-linux-arm64-build,
# lb-linux-arm64-release): the tools the fetch scripts and Chromium's gclient hooks need (the
# Android optimisation profile download unpacks with bzip2), and sccache, built with our patches by
# chromium/scripts/build-sccache.sh with Ubuntu's cargo. Every Linux-hosted Chromium job (Android
# and Linux desktop) runs this first, as root, and so does the Linux arm64 unit-test job on
# Graviton (python3, sudo and lsb-release for install-build-deps).
#
#   desktop/scripts/linux-build-host.sh            Android, Linux arm64 unit tests
#   desktop/scripts/linux-build-host.sh desktop    Linux desktop build: also ninja (the desktop
#                                                  tarball has none) and clang-format (Crubit
#                                                  formats its generated code with it; ungoogled
#                                                  prunes Chromium's)
#
# Chromium's own build dependencies come later, from the fetched tree's
# build/install-build-deps.sh, which knows what that Chromium version needs.
#
# sccache keeps its cache in S3 (SCCACHE_BUCKET, SCCACHE_REGION, SCCACHE_S3_KEY_PREFIX, set by the
# CI job), with the host's instance role: merge-request builds write sccache/mr/, protected-ref
# builds sccache/release/ (docs/design.md §14).
set -euo pipefail

extra=()
case "${1:-}" in
  "") ;;
  desktop) extra=(clang-format ninja-build) ;;
  *) echo "usage: linux-build-host.sh [desktop]" >&2; exit 1 ;;
esac
[ "$(id -u)" = 0 ] || { echo "error: run as root (a CI container)" >&2; exit 1; }
export DEBIAN_FRONTEND=noninteractive
apt-get update -qq
apt-get install -y -qq --no-install-recommends \
  bzip2 ca-certificates cargo curl file git lsb-release patch python3 sudo xz-utils "${extra[@]+"${extra[@]}"}"

"$(dirname "$0")/../../chromium/scripts/build-sccache.sh" /usr/local/bin

# Whether this container gets the host's instance role, which sccache's S3 cache signs its
# requests with (IMDSv2; the build hosts allow a container's extra hop). Prints the role's name,
# never its credentials. Never fails: without the role, the build runs without the cache
# (chromium/scripts/lib.sh, write_gn_args).
token="$(curl -fsS -m 3 -X PUT http://169.254.169.254/latest/api/token \
  -H 'X-aws-ec2-metadata-token-ttl-seconds: 60' 2>/dev/null || true)"
if [ -n "$token" ]; then
  role="$(curl -fsS -m 3 -H "X-aws-ec2-metadata-token: $token" \
    http://169.254.169.254/latest/meta-data/iam/security-credentials/ 2>/dev/null || true)"
  echo "Instance role: ${role:-none}"
else
  echo "Instance metadata: not reachable from this container"
fi
